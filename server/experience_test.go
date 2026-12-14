package memo

import (
	"bufio"
	"bytes"
	"context"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
	"time"
)

func TestPreferencesUpgradeNine(t *testing.T) {
	path := filepath.Join(t.TempDir(), "db")
	db, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	f := &adminFixture{testEnv: attachEnv(t, db, Config{Epoch: uuid(), DevHTTP: true, AdminOrigin: adminIP})}
	owner := f.owner(t)
	f.policy(t, func(p *instancePolicy) { p.Name = "existing" })
	if _, err = db.db.Exec("DROP TABLE instance_preferences; DELETE FROM schema_migrations WHERE version=10; PRAGMA user_version=9"); err != nil {
		t.Fatal(err)
	}
	checkClose(t, db)
	db, err = Open(path)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { checkClose(t, db) })
	f = &adminFixture{testEnv: attachEnv(t, db, f.api.cfg)}
	f.token = f.call(t, "login", adminData{"username": owner["email"], "password": owner["password"]}, 200)["session"].(string)
	data := f.call(t, "overview", adminData{}, 200)
	if data["policy"].(map[string]any)["name"] != "existing" || data["siteVersion"] != "1" || data["stats"].(map[string]any)["schema"] != float64(10) {
		t.Fatal("policy or schema lost")
	}
}

func TestSiteScopeContentAndHistoricalInvitations(t *testing.T) {
	f := adminEnv(t, adminIP)
	get := func(path string) *httptest.ResponseRecorder { return f.send(httptest.NewRequest("GET", path, nil)) }
	if r := get(adminIP + "/"); r.Code != 200 || !strings.Contains(r.Body.String(), "/admin/") || !strings.Contains(r.Body.String(), "Powered by 阳墨随记") {
		t.Fatal("missing setup")
	}
	bodyEN := get(adminIP + "/?lang=en").Body.String()
	if !strings.Contains(bodyEN, `class="download" href="https://memo.djhx.site/"`) || !strings.Contains(bodyEN, `href="https://github.com/Koril33/djhx-memo"`) || strings.Contains(bodyEN, "/releases/latest") {
		t.Fatal("welcome page download or repository destination")
	}
	if get("http://else.invalid/").Code == 200 || get(adminIP+"/v1/sync/status").Code != 401 {
		t.Fatal("scope")
	}
	f.owner(t)
	cfg := siteDefaults()
	cfg.Name = "<script>alert(1)</script>"
	cfg.ShowAdmin = false
	cfg.ShowLinks = false
	cfg.Notice = "Welcome"
	cfg.Help = "javascript:void(0)"
	set := func(status int) { f.call(t, "site", adminData{"version": "1", "site": cfg}, status) }
	set(400)
	cfg.Help = ""
	set(200)
	set(409)
	var public map[string]any
	if json.Unmarshal(get(adminIP+"/instance/brand.json").Body.Bytes(), &public) != nil || len(public) != 2 || public["name"] != cfg.Name || public["logo"] != false {
		t.Fatal("public brand projection")
	}
	body := get(adminIP + "/").Body.String()
	if strings.Contains(body, cfg.Name) || !strings.Contains(body, "&lt;script&gt;") || strings.Contains(body, "/admin/") || !strings.Contains(body, "Welcome") {
		t.Fatal("unsafe or missing text")
	}
	id := f.call(t, "issue", adminData{"value": 1}, 200)["id"]
	f.call(t, "forget", adminData{"id": id}, 409)
	f.call(t, "cancel", adminData{"id": id}, 200)
	hist := f.call(t, "inviteHistory", adminData{"id": "revoked", "query": "", "offset": 0}, 200)
	if len(hist["rows"].([]any)) != 1 {
		t.Fatal("history")
	}
	f.call(t, "forget", adminData{"id": id}, 200)
	f.call(t, "forget", adminData{"id": id}, 409)
	who := f.account(t, "sample")
	f.call(t, "issue", adminData{"value": 1}, 200)
	if _, err := f.store.db.Exec("UPDATE invitations SET expires_at=? WHERE used_at IS NULL", stamp(f.store.now().Add(-93*24*time.Hour))); err != nil {
		t.Fatal(err)
	}
	f.call(t, "prune", adminData{"value": 2}, 409)
	f.call(t, "prune", adminData{"value": 1}, 200)
	hist = f.call(t, "inviteHistory", adminData{"id": "used", "query": "sample", "offset": 0}, 200)
	row := hist["rows"].([]any)[0].(map[string]any)
	f.call(t, "forget", adminData{"id": row["id"]}, 200)
	if _, err := f.store.authenticate(t.Context(), who.Token); err != nil {
		t.Fatal("registration lost")
	}
}

func TestPauseRetainsUserRevoke(t *testing.T) {
	f := adminEnv(t, adminIP)
	f.owner(t)
	a := f.account(t, "example")
	id := uuid()
	f.push(t, a, Operation{uuid(), id, "0", "synthetic", false})
	grant := apiShare(t, f.api, a, id, shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1"})
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = true })
	if sharePageRequest(t, f.api, "GET", grant.Share.URL).Code != 404 || shareRequest(t, f.api, "GET", "/v1/shares", a, nil).Code != 200 {
		t.Fatal("pause scope")
	}
	op, _ := json.Marshal(shareWrite{Action: "rotate", ID: uuid(), Version: grant.Version, NoteRev: "1"})
	if shareRequest(t, f.api, "POST", "/v1/notes/"+id+"/share", a, op).Code != 404 {
		t.Fatal("rotation")
	}
	apiShare(t, f.api, a, id, shareWrite{Action: "revoke", ID: uuid(), Version: grant.Version})
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = false })
	if sharePageRequest(t, f.api, "GET", grant.Share.URL).Code != 404 {
		t.Fatal("revoked link revived")
	}
}

func TestRecentFailureDetails(t *testing.T) {
	f := adminEnv(t, adminIP)
	f.owner(t)
	tr := f.api.traffic
	now := time.Now()
	tr.started = now.Add(-10 * time.Minute)
	w := &trafficWriter{ResponseWriter: httptest.NewRecorder(), status: http.StatusOK}
	req := httptest.NewRequest("GET", "/v1/attachments/private-path", nil)
	writeError(w, req, apiError("ATTACHMENTS_DISABLED"))
	// Seed fixed minute buckets rather than sleeping across minute boundaries.
	add := func(when time.Time, writer *trafficWriter) {
		minute := when.Unix() / 60
		b := &tr.history[minute%60]
		b.Minute = minute
		b.add(writer.status, 1)
		b.recordFailure(writer, routeGroup(req.URL.Path), when)
	}
	when := now.Add(-time.Minute)
	add(when, w)
	_, old := tr.snapshot()
	add(when, w)
	d := f.call(t, "overview", adminData{}, 200)
	if d["incidents"].(map[string]any)["recentErrors"] != "active" {
		t.Fatal("isolated error missing")
	}
	_, recent := tr.snapshot()
	for _, test := range []struct {
		history []minuteCount
		want    int64
	}{{old, 1}, {recent, 2}} {
		var seen bool
		for _, b := range test.history {
			if b.Minute == when.Unix()/60 && len(b.Failures) == 1 {
				r := b.Failures[0]
				seen = r.Group == "images" && r.Status == http.StatusServiceUnavailable && r.Count == test.want && r.Reason == "ATTACHMENTS_DISABLED" && r.Last == stamp(when)
			}
		}
		if !seen {
			t.Fatal("minute attribution or snapshot isolation")
		}
	}
	add(now.Add(-2*time.Minute), &trafficWriter{status: http.StatusInternalServerError, reason: "private-error"})
	d = f.call(t, "overview", adminData{}, 200)
	raw, _ := json.Marshal(d)
	if d["incidents"].(map[string]any)["server"] != "active" || bytes.Contains(raw, []byte("private-")) || !bytes.Contains(raw, []byte("ATTACHMENTS_DISABLED")) {
		t.Fatal("repeated error classification or redaction")
	}
	tr.history = [60]minuteCount{}
	add(now.Add(-6*time.Minute), w)
	d = f.call(t, "overview", adminData{}, 200)
	inc := d["incidents"].(map[string]any)
	if inc["server"] != nil || inc["recentErrors"] != nil {
		t.Fatal("stale HTTP alert")
	}
}

func TestAlertLifecycleAndWebhook(t *testing.T) {
	f := adminEnv(t, adminIP)
	f.owner(t)
	var messages = make(chan notice, 8)
	peer := httptest.NewTLSServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var n notice
		if r.Method != "POST" || json.NewDecoder(r.Body).Decode(&n) != nil {
			t.Error("webhook format")
			w.WriteHeader(400)
			return
		}
		messages <- n
		w.WriteHeader(204)
	}))
	defer peer.Close()
	tr := noticeTransport{func(ctx context.Context, network, address string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, network, peer.Listener.Addr().String())
	}, peer.Client().Transport.(*http.Transport).TLSClientConfig}
	f.api.transport = &tr
	n, v, err := loadNotify(t.Context(), f.store.db, f.epoch)
	if err != nil {
		t.Fatal(err)
	}
	in := n.channelInput
	in.Hook = true
	for _, bad := range []string{"http://example.com", "https://127.0.0.1", "https://[::1]", "https://10.1.1.1", "https://169.254.169.254"} {
		in.Endpoint = bad
		if in.valid() {
			t.Fatal("unsafe endpoint")
		}
	}
	if _, err = publicDial(t.Context(), "tcp", "localhost:443"); err == nil {
		t.Fatal("loopback dial")
	}
	in.Endpoint = "https://example.com/" + randomToken()
	in.Events = []string{"security"}
	in.HookEvents = []string{"jobs"}
	in.Offsite = true
	f.call(t, "notify", adminData{"version": v, "notify": in}, 200)
	d := f.call(t, "overview", adminData{}, 200)
	raw, _ := json.Marshal(d)
	if bytes.Contains(raw, []byte(in.Endpoint)) || len(d["incidents"].(map[string]any)) != 0 {
		t.Fatal("unexpected alert or private URL")
	}
	f.call(t, "hookTest", adminData{"version": "2"}, 200)
	if (<-messages).State != "test" {
		t.Fatal("test webhook")
	}
	report := func(status string) {
		if err = f.store.ReportAdminJob(t.Context(), f.epoch, "offsite", status); err != nil {
			t.Fatal(err)
		}
		f.api.dispatch(t.Context())
	}
	report("failed")
	report("failed")
	report("ok")
	if len(messages) != 2 || (<-messages).State != "failed" || (<-messages).State != "resolved" {
		t.Fatal("duplicate or missing incident")
	}
	n, v, _ = loadNotify(t.Context(), f.store.db, f.epoch)
	n.Offsite = false
	inactive := delivery{Active: map[string]string{"offsite": "overdue"}, Failed: true, Last: stamp(f.store.now().Add(-10 * time.Minute))}
	after := f.api.deliver(t.Context(), n, false, inactive, map[string]string{}, v)
	if !after.Failed || after.Last != inactive.Last || len(messages) > 0 || len(after.Active) > 0 {
		t.Fatal("incorrect success after disabling a deadline")
	}
	restored, _, err := loadNotify(t.Context(), f.store.db, uuid())
	if err != nil || restored.Hook || restored.Endpoint != "" {
		t.Fatal("old destination after restore")
	}
}

func TestMailVerificationAndTransport(t *testing.T) {
	f := adminEnv(t, adminIP)
	f.owner(t)
	n, v, err := loadNotify(t.Context(), f.store.db, f.epoch)
	if err != nil {
		t.Fatal(err)
	}
	in := n.channelInput
	in.Mail = true
	in.Host = "example.com"
	in.TLS = "tls"
	in.From = "sender@example.test"
	in.Recipient = "receiver@example.test"
	in.User = "test"
	in.Secret = randomToken()
	f.call(t, "notify", adminData{"version": v, "notify": in}, 200)
	in.Secret = ""
	in.Host = "other.test"
	f.call(t, "notify", adminData{"version": "2", "notify": in}, 400)
	ctx := t.Context()
	server := httptest.NewTLSServer(http.NotFoundHandler())
	defer server.Close()
	tr := noticeTransport{func(context.Context, string, string) (net.Conn, error) { return nil, errDelivery }, server.Client().Transport.(*http.Transport).TLSClientConfig}
	f.api.transport = &tr
	failed := f.call(t, "mailTest", adminData{"version": "2"}, 502)
	if failed["error"] != "delivery" || failed["stage"] != "connect" {
		t.Fatal("missing SMTP connection guidance")
	}
	n, _, _ = loadNotify(ctx, f.store.db, f.epoch)
	if n.Proof != "" || n.Verified {
		t.Fatal("failed send changed verification")
	}
	captured := make(chan string, 1)
	reject := make(chan struct{}, 1)
	reject <- struct{}{}
	tr.dial = func(context.Context, string, string) (net.Conn, error) {
		a, b := net.Pipe()
		go func() {
			defer func() { _ = b.Close() }()
			_ = b.SetDeadline(time.Now().Add(5 * time.Second))
			conn := tls.Server(b, server.TLS)
			reader := bufio.NewReader(conn)
			write := func(text string) { _, _ = fmt.Fprint(conn, text+"\r\n") }
			write("220 ready")
			for {
				line, e := reader.ReadString('\n')
				if e != nil {
					return
				}
				switch strings.Fields(line)[0] {
				case "EHLO":
					write("250-localhost\r\n250 AUTH PLAIN")
				case "AUTH":
					select {
					case <-reject:
						write("535 do not echo " + in.User)
					default:
						write("235 ok")
					}
				case "DATA":
					write("354 send")
					for {
						row, readErr := reader.ReadString('\n')
						if readErr != nil {
							return
						}
						if row == ".\r\n" {
							break
						}
						if match := regexp.MustCompile("code: ([0-9]{6})").FindStringSubmatch(row); match != nil {
							captured <- match[1]
						}
					}
					write("250 ok")
				case "QUIT":
					write("221 bye")
					return
				default:
					write("250 ok")
				}
			}
		}()
		return a, nil
	}
	failed = f.call(t, "mailTest", adminData{"version": "2"}, 502)
	if failed["error"] != "delivery" || failed["stage"] != "smtp_auth" || len(failed) != 2 {
		t.Fatal("SMTP login failure not sanitized")
	}
	d := f.call(t, "overview", adminData{}, 200)
	if len(d["incidents"].(map[string]any)) > 0 || d["notify"].(map[string]any)["pending"] != false {
		t.Fatal("admin test counted as service incident or verification")
	}
	f.call(t, "mailTest", adminData{"version": "2"}, 200)
	f.call(t, "verifyMail", adminData{"version": "3", "code": "wrong"}, 400)
	select {
	case code := <-captured:
		f.call(t, "verifyMail", adminData{"version": "3", "code": code}, 200)
	default:
		t.Fatal("verification mail missing")
	}
	n, _, _ = loadNotify(ctx, f.store.db, f.epoch)
	if n.Proof != "" || !n.Verified {
		t.Fatal("missing verification")
	}
	data, _ := json.Marshal(f.call(t, "overview", adminData{}, 200))
	if bytes.Contains(data, []byte(n.Secret)) {
		t.Fatal("password disclosed")
	}
}
