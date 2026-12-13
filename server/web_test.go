package memo

import (
	"archive/zip"
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type webTestEnv struct {
	store  *Store
	server *httptest.Server
	epoch  string
	client *http.Client
}

func setupWebTest(t *testing.T) webTestEnv {
	t.Helper()
	store, err := Open(filepath.Join(t.TempDir(), "memo.db"))
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewUnstartedServer(nil)
	epoch := uuid()
	api, err := New(store, Config{Epoch: epoch, WebOrigin: "https://" + server.Listener.Addr().String(), RegisterAttempts: 100})
	if err != nil {
		server.Close()
		_ = store.Close()
		t.Fatal(err)
	}
	server.Config.Handler = api.Handler()
	server.StartTLS()
	t.Cleanup(func() {
		_ = api.Shutdown(context.Background())
		server.Close()
		_ = store.Close()
	})
	return webTestEnv{store, server, epoch, server.Client()}
}

func (env webTestEnv) request(t *testing.T, method, path, origin string, cookie *http.Cookie, tag string, body any) (int, []byte, http.Header) {
	t.Helper()
	var reader io.Reader
	if body != nil {
		raw, err := json.Marshal(body)
		if err != nil {
			t.Fatal(err)
		}
		reader = bytes.NewReader(raw)
	}
	request, err := http.NewRequest(method, env.server.URL+path, reader)
	if err != nil {
		t.Fatal(err)
	}
	if origin != "" {
		request.Header.Set("Origin", origin)
	}
	if body != nil {
		request.Header.Set("Content-Type", "application/json")
	}
	if cookie != nil {
		request.AddCookie(cookie)
	}
	request.Header.Set("X-Memo-Protocol", "2")
	request.Header.Set(attachmentEpochHeader, env.epoch)
	if tag != "" {
		request.Header.Set(webSessionHeader, tag)
	}
	response, err := env.client.Do(request)
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, response.Body)
	raw, err := io.ReadAll(response.Body)
	if err != nil {
		t.Fatal(err)
	}
	return response.StatusCode, raw, response.Header
}

func (env webTestEnv) webAccount(t *testing.T, username string) (webSession, *http.Cookie, authRequest) {
	t.Helper()
	_, invite, err := env.store.CreateInvitation(context.Background(), time.Hour)
	if err != nil {
		t.Fatal(err)
	}
	request := authRequest{Username: username, Password: "web testing password", DeviceID: uuid(), DeviceName: "Test browser", InviteCode: invite}
	status, raw, headers := env.request(t, "POST", "/web-api/register", env.server.URL, nil, "", request)
	if status != http.StatusCreated || headers.Get("Cache-Control") != "no-store" {
		t.Fatalf("register: status=%d", status)
	}
	var session webSession
	if err := json.Unmarshal(raw, &session); err != nil || session.Tag == "" || session.Epoch != env.epoch || session.DeviceID != request.DeviceID {
		t.Fatal("invalid session response")
	}
	cookies := (&http.Response{Header: headers}).Cookies()
	if len(cookies) != 1 || cookies[0].Name != "__Host-djhx_memo_web" || cookies[0].Path != "/" || cookies[0].Domain != "" || !cookies[0].Secure || !cookies[0].HttpOnly ||
		cookies[0].SameSite != http.SameSiteStrictMode || bytes.Contains(raw, []byte(cookies[0].Value)) || bytes.Contains(raw, []byte(`"token"`)) {
		t.Fatal("unsafe session credential response")
	}
	return session, cookies[0], request
}

func TestWebSessionOriginAndReplacement(t *testing.T) {
	env := setupWebTest(t)
	session, cookie, login := env.webAccount(t, "websession")
	login.InviteCode = ""
	for _, origin := range []string{"", "https://unrelated.example"} {
		status, _, headers := env.request(t, "POST", "/web-api/login", origin, nil, "", login)
		if status != http.StatusForbidden || headers.Get("Set-Cookie") != "" || headers.Get("Access-Control-Allow-Origin") != "" {
			t.Fatalf("origin rejection status=%d", status)
		}
	}
	for _, variant := range []string{cookie.Value, strings.TrimPrefix(cookie.Value, webCredentialPrefix)} {
		request, err := http.NewRequest("GET", env.server.URL+"/v1/devices", nil)
		if err != nil {
			t.Fatal(err)
		}
		request.Header.Set("Authorization", "Bearer "+variant)
		response, err := env.client.Do(request)
		if err != nil {
			t.Fatal(err)
		}
		_ = response.Body.Close()
		if response.StatusCode != http.StatusUnauthorized {
			t.Fatalf("Web credential crossed native boundary: %d", response.StatusCode)
		}
	}
	status, raw, _ := env.request(t, "GET", "/web-api/session", "", cookie, "", nil)
	var current webSession
	if status != http.StatusOK || json.Unmarshal(raw, &current) != nil || current != session {
		t.Fatal("session lookup did not preserve binding")
	}
	status, _, _ = env.request(t, "GET", "/web-api/v1/devices", "", cookie, "", nil)
	if status != http.StatusUnauthorized {
		t.Fatalf("untagged protected request: %d", status)
	}
	status, raw, headers := env.request(t, "POST", "/web-api/login", env.server.URL, cookie, "", login)
	if status != http.StatusOK || json.Unmarshal(raw, &current) != nil || current.Tag == session.Tag {
		t.Fatalf("session replacement: %d", status)
	}
	newCookie := (&http.Response{Header: headers}).Cookies()[0]
	for _, staleCookie := range []*http.Cookie{cookie, newCookie} {
		status, _, headers := env.request(t, "POST", "/web-api/logout", env.server.URL, staleCookie, session.Tag, nil)
		if status != http.StatusUnauthorized || headers.Get("Set-Cookie") != "" {
			t.Fatalf("stale logout: %d", status)
		}
	}
	status, _, _ = env.request(t, "GET", "/web-api/v1/devices", "", newCookie, current.Tag, nil)
	if status != http.StatusOK {
		t.Fatalf("replacement device session unavailable: %d", status)
	}
	for _, path := range []string{"/web-api/v1/auth/login", "/web-api/v1/sync/pull", "/web-api/v1/attachments/gc", "/web-api/s/anything"} {
		status, _, _ := env.request(t, "GET", path, "", newCookie, current.Tag, nil)
		if status != http.StatusNotFound {
			t.Fatalf("unlisted route: %d", status)
		}
	}
	status, _, headers = env.request(t, "POST", "/web-api/logout", env.server.URL, newCookie, current.Tag, nil)
	if status != http.StatusNoContent || headers.Get("Set-Cookie") != "" {
		t.Fatalf("logout: %d", status)
	}
	status, _, _ = env.request(t, "GET", "/web-api/session", "", newCookie, "", nil)
	if status != http.StatusUnauthorized {
		t.Fatalf("revoked browser credential survived: %d", status)
	}
}

func TestWebTransportUsesConfiguredOriginMode(t *testing.T) {
	store, err := Open(filepath.Join(t.TempDir(), "memo.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, store)
	for _, origin := range []string{"http://external.test", "https://external.test/path", "https://user@external.test", "https://external.test:443"} {
		if _, err := New(store, Config{Epoch: uuid(), WebOrigin: origin, DevHTTP: true}); err == nil {
			t.Fatalf("noncanonical Web origin accepted: %s", origin)
		}
	}
	for _, target := range []struct {
		origin string
		host   string
		peer   string
		status int
	}{
		{"https://external.test", "external.test", "127.0.0.1:50123", http.StatusForbidden},
		{"http://127.0.0.1:5173", "127.0.0.1:5173", "192.0.2.20:50123", http.StatusForbidden},
		{"http://127.0.0.1:5173", "127.0.0.1:5173", "127.0.0.1:50123", http.StatusUnauthorized},
		{"", "127.0.0.1:5173", "127.0.0.1:50123", http.StatusNotFound},
	} {
		api, err := New(store, Config{Epoch: uuid(), WebOrigin: target.origin, DevHTTP: true})
		if err != nil {
			t.Fatal(err)
		}
		request := httptest.NewRequest("GET", "http://"+target.host+"/web-api/session", nil)
		request.RemoteAddr = target.peer
		response := httptest.NewRecorder()
		api.Handler().ServeHTTP(response, request)
		if response.Code != target.status {
			t.Fatalf("origin %q and peer %s yielded %d, want %d", target.origin, target.peer, response.Code, target.status)
		}
	}
}

func (env webTestEnv) push(t *testing.T, endpoint string, session webSession, cookie *http.Cookie, operations ...Operation) []Result {
	t.Helper()
	status, raw, _ := env.request(t, "POST", endpoint, env.server.URL, cookie, session.Tag, map[string]any{"epoch": env.epoch, "ops": operations})
	var reply struct {
		Epoch   string   `json:"epoch"`
		Results []Result `json:"results"`
	}
	if status != http.StatusOK || json.Unmarshal(raw, &reply) != nil || len(reply.Results) != len(operations) || reply.Epoch != env.epoch {
		t.Fatalf("push: %d", status)
	}
	return reply.Results
}

func TestWebSearchScopedCursorStrictDeletionAndSelectedExport(t *testing.T) {
	env := setupWebTest(t)
	a, aCookie, nativeLogin := env.webAccount(t, "webowner")
	b, bCookie, _ := env.webAccount(t, "webother")
	digest := strings.Repeat("a", 64)
	first, second, other := uuid(), uuid(), uuid()
	content := "# 中文标题\n\n![中文图][private]\n\n[private]: djhx:attachment/sha256/" + digest
	created := env.push(t, "/web-api/v1/sync/push", a, aCookie,
		Operation{uuid(), first, "0", content, false}, Operation{uuid(), second, "0", "# Other title\n正文也有中文。", false})
	if created[0].Status != "accepted" || created[1].Status != "accepted" {
		t.Fatal("initial edits did not commit")
	}
	env.push(t, "/web-api/v1/sync/push", b, bCookie, Operation{uuid(), other, "0", "中文 in other account", false})
	path := "/web-api/notes?query=" + url.QueryEscape("中文") + "&limit=1"
	type searchReply struct {
		Notes []webNoteSummary `json:"notes"`
		Next  *string          `json:"next_cursor"`
	}
	status, raw, _ := env.request(t, "GET", path, "", aCookie, a.Tag, nil)
	var page searchReply
	if status != http.StatusOK || json.Unmarshal(raw, &page) != nil || len(page.Notes) != 1 || page.Notes[0].ID != first || page.Next == nil ||
		bytes.Contains(raw, []byte(digest)) || bytes.Contains(raw, []byte(`"content"`)) || !bytes.Contains(raw, []byte(`"hit":true`)) {
		t.Fatalf("search page: %d", status)
	}
	firstCursor := *page.Next
	status, raw, _ = env.request(t, "GET", path+"&cursor="+firstCursor, "", aCookie, a.Tag, nil)
	if status != http.StatusOK || json.Unmarshal(raw, &page) != nil || len(page.Notes) != 1 || page.Notes[0].ID != second || page.Next != nil {
		t.Fatalf("search continuation: %d", status)
	}
	status, _, _ = env.request(t, "GET", path+"&cursor="+firstCursor, "", bCookie, b.Tag, nil)
	if status != http.StatusConflict {
		t.Fatalf("foreign cursor: %d", status)
	}
	status, raw, _ = env.request(t, "GET", "/web-api/notes?query="+digest, "", aCookie, a.Tag, nil)
	if status != http.StatusOK || json.Unmarshal(raw, &page) != nil || len(page.Notes) != 0 {
		t.Fatalf("private target searchable: %d", status)
	}
	status, _, _ = env.request(t, "GET", "/web-api/notes/"+other, "", aCookie, a.Tag, nil)
	if status != http.StatusNotFound {
		t.Fatalf("foreign note detail: %d", status)
	}
	// Use a second native device to advance the authoritative revision.
	nativeLogin.InviteCode, nativeLogin.DeviceID = "", uuid()
	status, raw, _ = env.request(t, "POST", "/v1/auth/login", "", nil, "", nativeLogin)
	var native Session
	if status != http.StatusOK || json.Unmarshal(raw, &native) != nil {
		t.Fatalf("native login: %d", status)
	}
	actor, err := env.store.authenticate(context.Background(), native.Token)
	if err != nil {
		t.Fatal(err)
	}
	out, _, err := env.store.push(context.Background(), actor, Operation{uuid(), first, "1", content + "\nNative write", false})
	if err != nil || out.Rev != "2" {
		t.Fatalf("native edit: %v", err)
	}
	strict := "/web-api/notes/set-deleted"
	stale := env.push(t, strict, a, aCookie, Operation{uuid(), first, "1", content, true})[0]
	if stale.Status != "error" || stale.Error == nil || stale.Error.Code != "WEB_NOTE_CHANGED" {
		t.Fatal("stale delete created a conflict or changed the note")
	}
	content += "\nNative write"
	deletion := Operation{uuid(), first, "2", content, true}
	deleted := env.push(t, strict, a, aCookie, deletion)[0]
	replay := env.push(t, strict, a, aCookie, deletion)[0]
	if deleted.Status != "accepted" || deleted.Rev != "3" || replay.Rev != deleted.Rev || replay.Seq != deleted.Seq {
		t.Fatal("strict delete was not idempotent")
	}
	status, raw, _ = env.request(t, "GET", "/web-api/export?deleted=true", "", aCookie, a.Tag, nil)
	checkWebZIP(t, status, raw, first)
	status, raw, _ = env.request(t, "GET", "/web-api/export?note_id="+first, "", aCookie, a.Tag, nil)
	checkWebZIP(t, status, raw, first)
	status, _, _ = env.request(t, "GET", "/web-api/export?note_id="+first+"&note_id="+other, "", aCookie, a.Tag, nil)
	if status != http.StatusNotFound {
		t.Fatalf("selected export returned an account subset: %d", status)
	}
	undo := env.push(t, strict, a, aCookie, Operation{uuid(), first, deleted.Rev, content, false})[0]
	redelete := env.push(t, strict, a, aCookie, Operation{uuid(), first, undo.Rev, content, true})[0]
	if undo.Status != "accepted" || undo.Rev != "4" || redelete.Status != "accepted" || redelete.Rev != "5" {
		t.Fatal("inverse strict changes did not advance the intended tombstone and restoration")
	}
	status, _, _ = env.request(t, "POST", "/web-api/v1/notes/purge", env.server.URL, aCookie, a.Tag, PurgeRequest{env.epoch, uuid(), first, redelete.Rev})
	if status != http.StatusOK {
		t.Fatalf("purge: %d", status)
	}
	status, _, _ = env.request(t, "GET", "/web-api/notes/"+first, "", aCookie, a.Tag, nil)
	if status != http.StatusNotFound {
		t.Fatalf("purged body available: %d", status)
	}
}

func TestWebExportRequiresMatchingEpoch(t *testing.T) {
	env := setupWebTest(t)
	a, aCookie, _ := env.webAccount(t, "exporter")
	env.push(t, "/web-api/v1/sync/push", a, aCookie, Operation{uuid(), uuid(), "0", "# 导出\n\n正文", false})
	do := func(epochHeader string) int {
		request, err := http.NewRequest("GET", env.server.URL+"/web-api/export?deleted=true", nil)
		if err != nil {
			t.Fatal(err)
		}
		request.Header.Set("X-Memo-Protocol", "2")
		request.Header.Set(webSessionHeader, a.Tag)
		if epochHeader != "" {
			request.Header.Set(attachmentEpochHeader, epochHeader)
		}
		request.AddCookie(aCookie)
		response, err := env.client.Do(request)
		if err != nil {
			t.Fatal(err)
		}
		checkClose(t, response.Body)
		return response.StatusCode
	}
	if do("") != http.StatusBadRequest {
		t.Fatal("missing epoch header accepted by text export")
	}
	if do(uuid()) != http.StatusConflict {
		t.Fatal("mismatched epoch header accepted by text export")
	}
	if do(env.epoch) != http.StatusOK {
		t.Fatal("matching epoch header rejected by text export")
	}
}

func TestWebProjectionBudget(t *testing.T) {
	var source strings.Builder
	for range 2049 {
		source.WriteString("![x](djhx:attachment/sha256/" + strings.Repeat("a", 64) + ")\n")
	}
	if _, complete := webProjection(source.String()); complete {
		t.Fatal("budget-exceeded projection reported complete")
	}
}

func TestWebSearchRejectsIncompleteProjection(t *testing.T) {
	env := setupWebTest(t)
	a, aCookie, _ := env.webAccount(t, "projection")
	var source strings.Builder
	source.WriteString("# needle\n\n")
	for range 2049 {
		source.WriteString("![x](djhx:attachment/sha256/" + strings.Repeat("a", 64) + ")\n")
	}
	env.push(t, "/web-api/v1/sync/push", a, aCookie, Operation{uuid(), uuid(), "0", source.String(), false})
	status, _, _ := env.request(t, "GET", "/web-api/notes?query="+url.QueryEscape("needle"), "", aCookie, a.Tag, nil)
	if status != http.StatusServiceUnavailable {
		t.Fatalf("incomplete projection search returned %d", status)
	}
}

func checkWebZIP(t *testing.T, status int, raw []byte, onlyNote string) {
	t.Helper()
	archive, err := zip.NewReader(bytes.NewReader(raw), int64(len(raw)))
	if status != http.StatusOK || err != nil || len(archive.File) != 2 || archive.File[0].Name != onlyNote+".md" || archive.File[1].Name != "manifest.json" {
		t.Fatalf("selected ZIP: status=%d valid=%v", status, err == nil)
	}
}

func TestWebEventTabsReceiveSameCommit(t *testing.T) {
	env := setupWebTest(t)
	session, cookie, _ := env.webAccount(t, "webtabs")
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
	defer cancel()
	var streams []*bufio.Reader
	for range 2 {
		request, err := http.NewRequestWithContext(ctx, "GET", env.server.URL+"/web-api/v1/events", nil)
		if err != nil {
			t.Fatal(err)
		}
		request.AddCookie(cookie)
		request.Header.Set(webSessionHeader, session.Tag)
		request.Header.Set("X-Memo-Protocol", "2")
		response, err := env.client.Do(request)
		if err != nil {
			t.Fatal(err)
		}
		defer checkClose(t, response.Body)
		if response.StatusCode != http.StatusOK {
			t.Fatalf("tab stream: %d", response.StatusCode)
		}
		reader := bufio.NewReader(response.Body)
		streams = append(streams, reader)
		readWebEvent(t, reader, "0")
	}
	env.push(t, "/web-api/v1/sync/push", session, cookie, Operation{uuid(), uuid(), "0", "notified", false})
	for _, reader := range streams {
		readWebEvent(t, reader, "1")
	}
}

func readWebEvent(t *testing.T, reader *bufio.Reader, head string) {
	t.Helper()
	event, err := reader.ReadString('\n')
	if err != nil || event != "event: sync\n" {
		t.Fatalf("missing sync event: %v", err)
	}
	data, err := reader.ReadString('\n')
	if err != nil || !strings.Contains(data, `"head_seq":"`+head+`"`) {
		t.Fatalf("unexpected sync head: %v", err)
	}
	if empty, err := reader.ReadString('\n'); err != nil || empty != "\n" {
		t.Fatalf("unterminated event: %v", err)
	}
}
