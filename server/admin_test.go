package memo

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/json"
	"image"
	"image/png"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

const adminIP = "http://192.0.2.10:8080"

type adminFixture struct {
	*testEnv
	token string
}

func (f *adminFixture) requestAdmin(cmd string, data any) *http.Request {
	raw, ok := data.([]byte)
	if !ok {
		raw, _ = json.Marshal(data)
	}
	origin := f.api.cfg.AdminOrigin
	r := httptest.NewRequest("POST", origin+"/admin/api/"+cmd, bytes.NewReader(raw))
	r.Header.Set("Origin", origin)
	r.Header.Set("Content-Type", "application/json")
	r.Header.Set("X-Memo-Admin", "1")
	r.Header.Set("X-Memo-Admin-Session", f.token)
	return r
}
func (f *adminFixture) send(r *http.Request) *httptest.ResponseRecorder {
	w := httptest.NewRecorder()
	f.api.Handler().ServeHTTP(w, r)
	return w
}
func (f *adminFixture) call(t *testing.T, cmd string, data any, status int) adminData {
	t.Helper()
	w := f.send(f.requestAdmin(cmd, data))
	if w.Code != status {
		t.Fatalf("admin %s got %d want %d", cmd, w.Code, status)
	}
	if w.Header().Get("Cache-Control") != "no-store" {
		t.Fatal("cache policy")
	}
	var value adminData
	if json.Unmarshal(w.Body.Bytes(), &value) != nil {
		t.Fatal("expected JSON")
	}
	return value
}
func (f *adminFixture) claim(t *testing.T) adminData {
	t.Helper()
	code, err := f.store.ClaimAdmin(t.Context(), f.epoch)
	if err != nil {
		t.Fatal(err)
	}
	return adminData{"code": code, "username": "owner", "email": "Owner@Example.test", "password": randomToken()}
}
func (f *adminFixture) owner(t *testing.T) adminData {
	t.Helper()
	data := f.claim(t)
	f.token = f.call(t, "setup", data, 200)["session"].(string)
	return data
}
func (f *adminFixture) policy(t *testing.T, edit func(*instancePolicy)) {
	t.Helper()
	p := *f.api.policy.Load()
	edit(&p)
	f.call(t, "settings", adminData{"policy": p}, 200)
}
func (f *adminFixture) row(t *testing.T, cmd, q string) map[string]any {
	t.Helper()
	rows := f.call(t, cmd, adminData{"query": q, "offset": 0}, 200)["rows"].([]any)
	if len(rows) != 1 {
		t.Fatalf("%s expected one row, got %d", cmd, len(rows))
	}
	return rows[0].(map[string]any)
}
func adminEnv(t *testing.T, origin string) *adminFixture {
	t.Helper()
	env := setup(t)
	cfg := env.api.cfg
	cfg.AdminOrigin = origin
	cfg.ShareOrigin = "https://share.example.test"
	return &adminFixture{testEnv: attachEnv(t, env.store, cfg)}
}

func TestAdminClaimAndTransport(t *testing.T) {
	env := setup(t)
	if status, _, _ := env.request("GET", "/admin/", "", nil); status != 404 {
		t.Fatal("enabled by default")
	}
	for _, origin := range []string{"http://site.test", "http://1.2.3.4/", "https://site.test:443", "https://site.test/path", "https://user@site.test"} {
		if _, err := New(env.store, Config{Epoch: env.epoch, AdminOrigin: origin}); err == nil {
			t.Fatal("accepted invalid origin")
		}
	}
	f := &adminFixture{testEnv: attachEnv(t, env.store, Config{Epoch: env.epoch, AdminOrigin: adminIP})}
	for _, check := range []struct {
		url    string
		status int
	}{{adminIP + "/admin", 302}, {adminIP + "/admin/", 200}, {adminIP + "/admin/app.js", 200}, {adminIP + "/admin/?query", 404}, {"https://192.0.2.10:8080/admin/", 404}, {"http://192.0.2.11:8080/admin/", 404}, {adminIP + "/admin/metrics", 404}} {
		w := f.send(httptest.NewRequest("GET", check.url, nil))
		if w.Code != check.status || w.Header().Get("Content-Security-Policy") == "" || w.Header().Get("Access-Control-Allow-Origin") != "" {
			t.Fatal("origin or route policy", check.url, w.Code)
		}
	}
	for _, header := range []string{"Origin", "X-Memo-Admin", "Authorization"} {
		r := f.requestAdmin("state", adminData{})
		r.Header.Set(header, "unrelated")
		if f.send(r).Code != 403 {
			t.Fatal("header accepted", header)
		}
	}
	f.call(t, "overview", adminData{}, 401)
	if f.call(t, "state", adminData{}, 200)["ready"] != false {
		t.Fatal("unexpected owner")
	}
	now := time.Now()
	f.store.now = func() time.Time { return now }
	expired := f.claim(t)
	now = now.Add(20 * time.Minute)
	f.call(t, "setup", expired, 403)
	stale := f.claim(t)
	data := f.claim(t)
	f.call(t, "setup", stale, 403)
	delete(stale, "email")
	f.call(t, "setup", stale, 400)
	stale["email"] = "bad"
	f.call(t, "setup", stale, 400)
	answers := make(chan *httptest.ResponseRecorder, 2)
	for range 2 {
		go func() { answers <- f.send(f.requestAdmin("setup", data)) }()
	}
	w, other := <-answers, <-answers
	if w.Code != 200 {
		w, other = other, w
	}
	if w.Code != 200 || other.Code != 403 || w.Header().Get("Set-Cookie") != "" {
		t.Fatal("claim not exclusive")
	}
	if _, err := f.store.ClaimAdmin(t.Context(), f.epoch); err == nil {
		t.Fatal("overwrote existing owner")
	}
	for _, name := range []string{"owner", "OWNER@EXAMPLE.TEST"} {
		f.token = f.call(t, "login", adminData{"username": name, "password": data["password"]}, 200)["session"].(string)
		f.call(t, "overview", adminData{}, 200)
	}
	f.call(t, "login", adminData{"username": "OWNER", "password": data["password"]}, 403)
	now = now.Add(30 * time.Minute)
	f.call(t, "overview", adminData{}, 401)
	for range 10 {
		f.call(t, "login", adminData{"username": "owner", "password": "short"}, 403)
	}
	f.call(t, "login", adminData{"username": "owner", "password": data["password"]}, 429)
}

func TestAdminSessionBindingAndRecovery(t *testing.T) {
	f := adminEnv(t, "https://admin.example.test")
	now := time.Now()
	f.store.now = func() time.Time { return now }
	data := f.claim(t)
	owner := f.send(f.requestAdmin("setup", data))
	read := func(w *httptest.ResponseRecorder) (*http.Cookie, string) {
		t.Helper()
		res := w.Result()
		defer checkClose(t, res.Body)
		var out adminData
		if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &out) != nil || out["session"] != nil || len(res.Cookies()) != 1 {
			t.Fatal("TLS session")
		}
		cookie := res.Cookies()[0]
		if !cookie.Secure || !cookie.HttpOnly || cookie.Path != "/" || cookie.SameSite != http.SameSiteStrictMode || cookie.MaxAge != 28800 {
			t.Fatal("cookie attributes")
		}
		return cookie, out["binding"].(string)
	}
	c1, b1 := read(owner)
	credentials := adminData{"username": "owner", "password": data["password"]}
	c2, b2 := read(f.send(f.requestAdmin("login", credentials)))
	send := func(command string, body adminData, c *http.Cookie, tag string, want int) {
		t.Helper()
		r := f.requestAdmin(command, body)
		r.AddCookie(c)
		r.Header.Set("X-Memo-Admin-Binding", tag)
		if f.send(r).Code != want {
			t.Fatalf("TLS session mismatch for %s", command)
		}
	}
	now = now.Add(7 * time.Hour)
	bind := f.requestAdmin("bind", adminData{})
	bind.AddCookie(c2)
	w := f.send(bind)
	var out adminData
	if w.Code != 200 || json.Unmarshal(w.Body.Bytes(), &out) != nil || out["remainingMs"] != float64(time.Hour.Milliseconds()) || out["binding"] != b2 {
		t.Fatal("reloading must not extend a session")
	}
	send("overview", adminData{}, c2, b1, 401)
	send("logout", adminData{}, c2, b1, 401)
	send("overview", adminData{}, c2, b2, 200)
	next := randomToken()
	send("password", adminData{"current": data["password"], "password": next}, c1, b1, 200)
	send("overview", adminData{}, c2, b2, 401)
	f.call(t, "login", credentials, 403)
	credentials["password"] = next
	c3, b3 := read(f.send(f.requestAdmin("login", credentials)))
	if err := f.store.ResetAdminPassword(t.Context(), randomToken()); err != nil {
		t.Fatal(err)
	}
	send("bind", adminData{}, c3, "", 401)
	send("overview", adminData{}, c3, b3, 401)
	f.call(t, "login", credentials, 403)
}

func TestAdminPolicyAccountIsolationAndRevocation(t *testing.T) {
	f := adminEnv(t, adminIP)
	owner := f.owner(t)
	a := f.account(t, "owner")
	secret := randomToken()
	note := uuid()
	f.push(t, a, Operation{uuid(), note, "0", secret, false})
	credential := f.token
	f.token = a.Token
	f.call(t, "overview", adminData{}, 401)
	f.token = credential
	if status, _, _ := f.request("GET", "/v1/sync/status", credential, nil); status != 401 {
		t.Fatal("management session accessed notes")
	}
	f.call(t, "login", adminData{"username": "owner", "password": "correct long password"}, 403)
	if f.call(t, "diagnose", adminData{}, 200)["ok"] != true {
		t.Fatal("integrity check")
	}
	inv := f.call(t, "issue", adminData{"value": 24}, 200)
	body := adminData{"username": "friend", "password": randomToken(), "invite_code": inv["code"], "device_id": uuid(), "device_name": "browser"}
	register := func(want int) {
		t.Helper()
		if status, _, _ := f.request("POST", "/v1/auth/register", "", body); status != want {
			t.Fatalf("register %d want %d", status, want)
		}
	}
	previous := f.api.policy.Load()
	f.policy(t, func(p *instancePolicy) { p.Name = "家庭笔记"; p.RegistrationPaused = true })
	f.call(t, "settings", adminData{"policy": previous}, 409)
	for _, data := range []string{`{"policy":{}}`, `{"policy":null}`, `{"policy":{"revision":1,"name":"a","name":"b"}}`} {
		f.call(t, "settings", []byte(data), 400)
	}
	for _, data := range []string{`{"value":1,"value":2}`, `{"value":null}`, `{"Value":2}`, `{"value":2,"unrelated":false}`} {
		f.call(t, "issue", []byte(data), 400)
	}
	register(403)
	again := attachEnv(t, f.store, Config{Epoch: f.epoch, DevHTTP: true})
	if status, _, _ := again.request("POST", "/v1/auth/register", "", body); status != 403 || again.api.policy.Load().Name != "家庭笔记" {
		t.Fatal("policy lost with admin disabled")
	}
	f.policy(t, func(p *instancePolicy) { p.RegistrationPaused = false })
	register(201)
	register(403)
	f.call(t, "cancel", adminData{"id": inv["id"]}, 409)
	unused := f.call(t, "issue", adminData{"value": 0}, 200)
	f.call(t, "cancel", adminData{"id": unused["id"]}, 200)
	body["invite_code"] = unused["code"]
	body["username"] = "unused"
	body["device_id"] = uuid()
	register(403)
	for _, cmd := range []string{"overview", "users", "devices", "shares", "invites", "audit"} {
		args := adminData{}
		if cmd != "overview" {
			args = adminData{"offset": 0, "query": ""}
		}
		raw, _ := json.Marshal(f.call(t, cmd, args, 200))
		for _, v := range []string{a.Token, hash(a.Token), credential, owner["code"].(string), owner["password"].(string), secret, inv["code"].(string), hash(inv["code"].(string))} {
			if bytes.Contains(raw, []byte(v)) {
				t.Fatalf("private field in %s", cmd)
			}
		}
	}
	row := f.row(t, "users", "owner")
	revision := adminData{"user": a.UserID, "version": row["version"]}
	f.call(t, "resume", revision, 409)
	f.call(t, "suspend", revision, 200)
	f.call(t, "quota", adminData{"user": a.UserID, "version": row["version"], "value": 50}, 409)
	if _, err := f.store.authenticate(t.Context(), a.Token); err == nil {
		t.Fatal("suspension kept live device")
	}
	login := func(want int) Session {
		t.Helper()
		status, raw, _ := f.request("POST", "/v1/auth/login", "", adminData{"username": "owner", "password": "correct long password", "device_id": a.DeviceID, "device_name": "fresh"})
		var who Session
		if status != want || json.Unmarshal(raw, &who) != nil {
			t.Fatal("login status", status)
		}
		return who
	}
	login(401)
	revision["version"] = f.row(t, "users", "owner")["version"]
	f.call(t, "resume", revision, 200)
	login(200)
	device := f.row(t, "devices", "owner")
	latest := login(200)
	selection := adminData{"id": a.DeviceID, "user": a.UserID, "version": device["version"]}
	f.call(t, "disconnect", selection, 409)
	selection["version"] = f.row(t, "devices", "owner")["version"]
	f.call(t, "disconnect", selection, 200)
	if _, err := f.store.authenticate(t.Context(), latest.Token); err == nil {
		t.Fatal("revocation ineffective")
	}
	f.call(t, "logout", adminData{}, 200)
	f.call(t, "overview", adminData{}, 401)
}

func TestAdminShareAndTraffic(t *testing.T) {
	f := adminEnv(t, adminIP)
	f.owner(t)
	note := uuid()
	a := f.account(t, "first")
	b := f.account(t, "second")
	create := func(who Session) string {
		f.push(t, who, Operation{uuid(), note, "0", "private text", false})
		return apiShare(t, f.api, who, note, shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1"}).Share.URL
	}
	pageA, pageB := create(a), create(b)
	page := func(link string, status int) {
		t.Helper()
		if sharePageRequest(t, f.api, "GET", link).Code != status {
			t.Fatal("share availability")
		}
	}
	page(pageA, 200)
	row := f.row(t, "shares", "first")
	raw, _ := json.Marshal(row)
	if bytes.Contains(raw, []byte("private text")) || bytes.Contains(raw, []byte("token")) || bytes.Contains(raw, []byte("/s/")) {
		t.Fatal("share detail disclosed")
	}
	one := adminData{"id": note, "user": a.UserID, "version": "0"}
	f.call(t, "revoke", one, 409)
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = true })
	page(pageA, 404)
	one["version"] = row["version"]
	f.call(t, "revoke", one, 200)
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = false })
	page(pageA, 404)
	page(pageB, 200)
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = true })
	batch := adminData{"version": "4", "value": 2}
	f.call(t, "revokeAll", batch, 409)
	batch["value"] = 1
	f.call(t, "revokeAll", batch, 200)
	f.policy(t, func(p *instancePolicy) { p.SharesPaused = false })
	page(pageB, 404)
	groups, _ := f.api.traffic.snapshot()
	if groups["push"].Requests != 2 || groups["sharing"].Rejected < 3 || groups["sharing"].Requests != 7 {
		t.Fatal("route classification or errors")
	}
}

func TestAdminUploadLimitAtPublication(t *testing.T) {
	store, cfg, a, _, _, _, _ := labStore(t)
	cfg.AdminOrigin = adminIP
	cfg.AttachmentsDir = filepath.Join(t.TempDir(), "images")
	cfg.AttachmentsUsers = []string{"all"}
	cfg.AttachmentsUploadsEnabled = true
	f := &adminFixture{testEnv: attachEnv(t, store, cfg)}
	f.owner(t)
	f.policy(t, func(p *instancePolicy) { p.Quota = 1 })
	img := image.NewNRGBA(image.Rect(0, 0, 540, 540))
	if _, err := rand.Read(img.Pix); err != nil {
		t.Fatal(err)
	}
	var buf bytes.Buffer
	if err := png.Encode(&buf, img); err != nil {
		t.Fatal(err)
	}
	raw := buf.Bytes()
	path, _ := imagePath(raw)
	put := func(status int) {
		t.Helper()
		assertImageStatus(t, f.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", raw), status)
	}
	put(403)
	f.call(t, "quota", adminData{"user": a.UserID, "version": "0", "value": 2}, 200)
	put(201)
	f.call(t, "quota", adminData{"user": a.UserID, "version": "1", "value": 0}, 200)
	f.policy(t, func(p *instancePolicy) { p.UploadsPaused = true })
	put(503)
	assertImageStatus(t, f.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 200)
	limits := f.imageRequest("GET", attachmentPrefix+"/limits", a.Token, cfg.Epoch, "", nil)
	assertImageStatus(t, limits, 200)
	var result struct {
		Enabled bool `json:"uploads_enabled"`
		Quota   int  `json:"quota_bytes"`
		Used    int  `json:"stored_bytes"`
	}
	if json.Unmarshal(limits.body, &result) != nil || result.Enabled || result.Quota != 1<<20 || result.Used != len(raw) {
		t.Fatal("effective limits")
	}
}

func TestAdminMigrationReportsAndMetrics(t *testing.T) {
	path := filepath.Join(t.TempDir(), "db")
	s, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	epoch := uuid()
	who := attachEnv(t, s, Config{Epoch: epoch, DevHTTP: true}).account(t, "existing")
	if _, err = s.db.Exec(dropAdminFixture + "DELETE FROM schema_migrations WHERE version>=9; PRAGMA user_version=8"); err != nil {
		t.Fatal(err)
	}
	checkClose(t, s)
	maintenance, err := OpenForMaintenance(path)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = maintenance.ClaimAdmin(t.Context(), epoch); err == nil {
		t.Fatal("maintenance migrated existing data")
	}
	checkClose(t, maintenance)
	s, err = Open(path)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { checkClose(t, s) })
	if _, err = s.authenticate(t.Context(), who.Token); err != nil {
		t.Fatal("existing account or token broken")
	}
	key := randomToken()
	file := filepath.Join(t.TempDir(), "credential")
	if err := os.WriteFile(file, []byte(key), 0600); err != nil {
		t.Fatal(err)
	}
	cfg := Config{Epoch: epoch, AdminOrigin: adminIP, MetricsFile: file, DevHTTP: true}
	f := &adminFixture{testEnv: attachEnv(t, s, cfg)}
	old := f.claim(t)
	cfg.Epoch = uuid()
	f = &adminFixture{testEnv: attachEnv(t, s, cfg)}
	f.call(t, "setup", old, 403)
	f.owner(t)
	if err := s.ReportAdminJob(t.Context(), epoch, "offsite", "ok"); err != nil {
		t.Fatal(err)
	}
	for _, state := range []string{"ok", "failed"} {
		if err := s.ReportAdminJob(t.Context(), cfg.Epoch, "backup", state); err != nil {
			t.Fatal(err)
		}
	}
	jobs := f.call(t, "overview", adminData{}, 200)["jobs"].([]any)
	if len(jobs) != 1 || jobs[0].(map[string]any)["success"] == nil || jobs[0].(map[string]any)["status"] != "failed" {
		t.Fatal("report epoch or last success lost")
	}
	if err := s.ReportAdminJob(context.Background(), epoch, "other", "ok"); err == nil {
		t.Fatal("arbitrary job recorded")
	}
	for _, tc := range []struct {
		ip, auth, forward string
		want              int
	}{
		{"127.0.0.1:1000", key, "", 200}, {"127.0.0.1:1000", key, "https", 404}, {"192.0.2.1:123", key, "", 404}, {"127.0.0.1:1000", who.Token, "", 404},
	} {
		r := httptest.NewRequest("GET", "/admin/metrics", nil)
		r.RemoteAddr = tc.ip
		r.Header.Set("Authorization", "Bearer "+tc.auth)
		r.Header.Set("X-Forwarded-Proto", tc.forward)
		got := f.send(r)
		if got.Code != tc.want || strings.Contains(got.Body.String(), who.Username) || strings.Contains(got.Body.String(), key) || tc.want == 200 && !strings.Contains(got.Body.String(), "memo_requests_total") {
			t.Fatal("metrics scope")
		}
	}
}
