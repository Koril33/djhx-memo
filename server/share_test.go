package memo

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"testing"
	"time"
)

func shareRequest(t *testing.T, api *Server, method, path string, session Session, raw []byte) *httptest.ResponseRecorder {
	t.Helper()
	w := httptest.NewRecorder()
	r := httptest.NewRequest(method, path, bytes.NewReader(raw))
	r.Header.Set("Authorization", "Bearer "+session.Token)
	r.Header.Set("X-Memo-Protocol", "2")
	r.Header.Set("X-Memo-Epoch", session.Epoch)
	r.Header.Set("Content-Type", "application/json")
	api.Handler().ServeHTTP(w, r)
	return w
}

func apiShare(t *testing.T, api *Server, session Session, note string, op shareWrite) shareState {
	t.Helper()
	raw, _ := json.Marshal(op)
	result := shareRequest(t, api, http.MethodPost, "/v1/notes/"+note+"/share", session, raw)
	var state shareState
	if result.Code != 200 || json.Unmarshal(result.Body.Bytes(), &state) != nil {
		t.Fatalf("share write failed (status %d)", result.Code)
	}
	return state
}

func sharePageRequest(t *testing.T, api *Server, method, address string) *httptest.ResponseRecorder {
	t.Helper()
	u, err := url.Parse(address)
	if err != nil {
		t.Fatal("fixture share URL malformed")
	}
	w := httptest.NewRecorder()
	r := httptest.NewRequest(method, u.RequestURI(), nil)
	r.Header.Set("Authorization", "Bearer deliberately-unrelated")
	r.Header.Set("Cookie", "test=unrelated")
	r.Header.Set("If-None-Match", `"any-rev"`)
	api.Handler().ServeHTTP(w, r)
	return w
}

func TestShareHTTPIsolationAndLiveContent(t *testing.T) {
	env := setup(t)
	a := env.account(t, "share_alice")
	b := env.account(t, "share_bob")
	api, err := New(env.store, Config{Epoch: env.epoch, DevHTTP: true, ShareOrigin: "https://shares.example.test"})
	if err != nil {
		t.Fatal(err)
	}
	id := uuid()
	env.push(t, a, Operation{uuid(), id, "0", "# Alice\n\n![alt](https://example.test/image)\n\n<script>example()</script>", false})
	env.push(t, b, Operation{uuid(), id, "0", "# Bob", false})
	op := shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1"}
	first := apiShare(t, api, a, id, op)
	second := apiShare(t, api, b, id, op)
	if first.Share == nil || second.Share == nil || first.Share.URL == second.Share.URL || first.Version != "1" {
		t.Fatal("distinct account grants required")
	}
	same := apiShare(t, api, a, id, op)
	if same.Share == nil || *same.Share != *first.Share {
		t.Fatal("retry changed the grant or expiry")
	}
	if w := shareRequest(t, api, http.MethodGet, "/v1/sync/status", a, nil); !strings.Contains(w.Body.String(), shareCapability) {
		t.Fatal("share capability missing")
	}
	w := sharePageRequest(t, api, http.MethodGet, first.Share.URL)
	body := w.Body.String()
	if w.Code != 200 || !strings.Contains(body, "<h1>Alice</h1>") || !strings.Contains(body, "&lt;script&gt;") ||
		!strings.Contains(body, "alt") || strings.Contains(body, "Bob") || strings.Contains(body, "<img") ||
		strings.Contains(body, "<script>") || strings.Contains(body, a.UserID) {
		t.Fatal("public rendering or tenant isolation failed")
	}
	if w.Header().Get("Cache-Control") != "no-store" || w.Header().Get("X-Robots-Tag") == "" ||
		w.Header().Get("Referrer-Policy") != "no-referrer" || w.Header().Get("ETag") != "" ||
		w.Header().Get("Content-Security-Policy") != shareCSP {
		t.Fatal("public headers")
	}
	head := sharePageRequest(t, api, http.MethodHead, second.Share.URL)
	if head.Code != 200 || head.Body.Len() != 0 {
		t.Fatal("HEAD disclosed a body or differed from GET")
	}
	invalidMethod := sharePageRequest(t, api, http.MethodPost, second.Share.URL)
	if invalidMethod.Code != 405 || invalidMethod.Header().Get("Allow") != "GET, HEAD" {
		t.Fatal("invalid public method")
	}
	if sharePageRequest(t, api, http.MethodGet, second.Share.URL+"?x=1").Code != 404 {
		t.Fatal("non-canonical URL allowed")
	}
	env.push(t, a, Operation{uuid(), id, "1", "# Updated", false})
	w = sharePageRequest(t, api, http.MethodGet, first.Share.URL)
	if w.Code != 200 || !strings.Contains(w.Body.String(), "<h1>Updated</h1>") {
		t.Fatal("link did not follow the authority")
	}
	for range cap(api.shares.render) {
		api.shares.render <- struct{}{}
	}
	busy := sharePageRequest(t, api, http.MethodGet, first.Share.URL)
	for range cap(api.shares.render) {
		<-api.shares.render
	}
	if busy.Code != 503 || busy.Header().Get("Retry-After") == "" {
		t.Fatal("public rendering capacity was not isolated")
	}
	if w = shareRequest(t, api, http.MethodGet, "/v1/shares", b, nil); w.Code != 200 ||
		!strings.Contains(w.Body.String(), second.Share.URL) || strings.Contains(w.Body.String(), first.Share.URL) {
		t.Fatal("account list crossed a tenant boundary")
	}
	other := uuid()
	env.push(t, a, Operation{uuid(), other, "0", "private", false})
	if w = shareRequest(t, api, http.MethodGet, "/v1/notes/"+other+"/share", b, nil); w.Code != 404 {
		t.Fatal("cross-account lookup did not return 404")
	}
	if status, _, _ := env.request(http.MethodPost, "/v1/auth/logout", b.Token, nil); status != 204 {
		t.Fatal("fixture device logout failed")
	}
	if shareRequest(t, api, http.MethodGet, "/v1/shares", b, nil).Code != 401 ||
		sharePageRequest(t, api, http.MethodGet, second.Share.URL).Code != 200 {
		t.Fatal("device logout removed account authority or allowed old management")
	}
	revoked := apiShare(t, api, a, id, shareWrite{Action: "revoke", ID: uuid(), Version: first.Version})
	if revoked.Share != nil || sharePageRequest(t, api, http.MethodGet, first.Share.URL).Code != 404 {
		t.Fatal("revoked share still accessible")
	}
}

func newSchemaTwoFixture(t *testing.T, path string) (*sql.DB, string, string) {
	t.Helper()
	db, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatal(err)
	}
	exec := func(statement string, args ...any) {
		t.Helper()
		if _, err := db.Exec(statement, args...); err != nil {
			t.Fatal(err)
		}
	}
	exec("CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, checksum TEXT NOT NULL, applied_at TEXT NOT NULL)")
	for i, name := range []string{"migrations/001_initial.sql", "migrations/002_permanent_deletion.sql"} {
		raw, err := migrations.ReadFile(name)
		if err != nil {
			t.Fatal(err)
		}
		exec(string(raw))
		exec("INSERT INTO schema_migrations VALUES (?,?,?)", i+1, hash(string(raw)), stamp(time.Now()))
	}
	exec("PRAGMA user_version=2")
	user, id := uuid(), uuid()
	exec("INSERT INTO users VALUES (?,?,?,?)", user, "migration_share", "fixture", stamp(time.Now()))
	exec("INSERT INTO notes VALUES (?,?,?,?,?,?,?,?,NULL,0)", user, id, "preserve me", false, 1, 1, stamp(time.Now()), stamp(time.Now()))
	if err := os.Chmod(path, 0600); err != nil {
		t.Fatal(err)
	}
	return db, user, id
}

func TestCombinedSchemaFiveUpgradeRollbackAndRetry(t *testing.T) {
	path := filepath.Join(t.TempDir(), "schema-two.db")
	db, user, id := newSchemaTwoFixture(t, path)
	exec := func(statement string, args ...any) {
		t.Helper()
		if _, err := db.Exec(statement, args...); err != nil {
			t.Fatal(err)
		}
	}
	// 003 commits independently. The first statement of 004 succeeds and the
	// second fails inside the same transaction as the first.
	exec("CREATE TABLE note_share_states (fixture TEXT)")
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	if s, err := Open(path); err == nil {
		_ = s.Close()
		t.Fatal("injected schema-four migration unexpectedly succeeded")
	}
	db, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatal(err)
	}
	var version, issued int
	if err := db.QueryRow("PRAGMA user_version").Scan(&version); err != nil || version != 3 {
		t.Fatal("failed migration did not leave the committed attachment schema")
	}
	if err := db.QueryRow("SELECT count(*) FROM sqlite_schema WHERE name='issued_share_tokens'").Scan(&issued); err != nil || issued != 0 {
		t.Fatal("failed migration left partial share state")
	}
	exec("DROP TABLE note_share_states")
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	s, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = s.Close() }()
	if err := s.db.QueryRow("PRAGMA user_version").Scan(&version); err != nil || version != 10 {
		t.Fatal("retry did not complete the 2→3→4→5→6→7→8→9 migration")
	}
	for i, name := range migrationNames {
		raw, err := migrations.ReadFile(name)
		var checksum string
		if err != nil || s.db.QueryRow("SELECT checksum FROM schema_migrations WHERE version=?", i+1).
			Scan(&checksum) != nil || checksum != hash(string(raw)) {
			t.Fatal("combined migration did not preserve history")
		}
	}
	if note, err := scanNote(s.db.QueryRow("SELECT "+noteColumns+" FROM notes WHERE user_id=? AND id=?", user, id)); err != nil || note.Content != "preserve me" {
		t.Fatal("schema-two note was not preserved after retry")
	}
}

func TestMaintenanceCopiesSchemaTwoWithoutMigrating(t *testing.T) {
	dir := t.TempDir()
	source, output := filepath.Join(dir, "source.db"), filepath.Join(dir, "backup.db")
	db, user, id := newSchemaTwoFixture(t, source)
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	store, err := OpenForMaintenance(source)
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, store)
	ctx := context.Background()
	if err := store.IntegrityCheck(ctx); err != nil {
		t.Fatal(err)
	}
	if err := store.Backup(ctx, output); err != nil {
		t.Fatal(err)
	}
	backup, err := OpenForMaintenance(output)
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, backup)
	for _, opened := range []*Store{store, backup} {
		if err := opened.validateMigrations(2); err != nil {
			t.Fatal(err)
		}
		var version int
		if err := opened.db.QueryRow("PRAGMA user_version").Scan(&version); err != nil || version != 2 {
			t.Fatalf("maintenance changed schema: %d %v", version, err)
		}
		if note, err := scanNote(opened.db.QueryRow("SELECT "+noteColumns+" FROM notes WHERE user_id=? AND id=?", user, id)); err != nil || note.Content != "preserve me" {
			t.Fatal("maintenance did not preserve the baseline note")
		}
	}
}

func TestShareRevokeFencesPendingCreateWithoutSyncChange(t *testing.T) {
	env := setup(t)
	ctx := context.Background()
	a := env.identity(t, env.account(t, "share_fence"))
	id := uuid()
	if _, _, err := env.store.push(ctx, a, Operation{uuid(), id, "0", "fixture", false}); err != nil {
		t.Fatal(err)
	}
	delayed := shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1", TTL: shareLifetime}
	revoke := shareWrite{Action: "revoke", ID: uuid(), Version: "0"}
	base := "https://shares.example.test"
	stopped, err := env.store.shareApply(ctx, a, id, env.epoch, base, revoke)
	if err != nil || stopped.Version != "1" || stopped.Share != nil {
		t.Fatal("revoke did not fence the absent state")
	}
	again, err := env.store.shareApply(ctx, a, id, env.epoch, base, revoke)
	if err != nil || again.Version != stopped.Version {
		t.Fatal("same revoke changed the state twice")
	}
	if _, err = env.store.shareApply(ctx, a, id, env.epoch, base, delayed); internal(err).Code != "SHARE_STATE_CHANGED" {
		t.Fatal("stale create was accepted after stop")
	}
	var head, changes, ops int
	if err = env.store.db.QueryRow(`SELECT head_seq,(SELECT count(*) FROM changes),(SELECT count(*) FROM processed_ops)
        FROM user_sync_state WHERE user_id=?`, a.UserID).Scan(&head, &changes, &ops); err != nil ||
		head != 1 || changes != 1 || ops != 1 {
		t.Fatal("share management modified the sync history")
	}
}

func TestShareMarkdownSafetyAndComplexity(t *testing.T) {
	source := "# Markdown\n\n- [x] Task\n\n~~Gone~~\n\n| A | B |\n|---|---|\n| C | D |\n\n"
	source += "[safe](https://example.test/test?a=1&b=2) [unsafe](javascript:example) <svg data-x='fixture'>"
	page := string(publicSharePage(source, "en"))
	for _, tag := range []string{"<table>", "<del>Gone</del>", `<input type="checkbox" disabled checked>`, `rel="noopener noreferrer nofollow"`, "&lt;svg"} {
		if !strings.Contains(page, tag) {
			t.Fatalf("expected safe output %s", tag)
		}
	}
	for _, tag := range []string{`href="javascript:`, "<svg ", "data-x=" + "\""} {
		if strings.Contains(page, tag) {
			t.Fatal("unexpected markup in share render")
		}
	}
	complex := strings.Repeat("<", maxContent)
	if page = string(publicSharePage(complex, "zh-CN")); len(page) > shareOutputLimit ||
		!strings.Contains(page, "这条笔记的正文结构超出了预览上限。") || strings.Contains(page, "&lt;&lt;") {
		t.Fatal("complex source must show a bounded preview message without source text")
	}
}

func TestShareDoesNotExposePrivateAttachmentInTitleOrFallback(t *testing.T) {
	digest := strings.Repeat("0123456789abcdef", 4)
	target := "djhx:attachment/sha256/" + digest + "?w=640&h=480"
	image := "![A private photo](" + target + ")"
	for _, source := range []string{
		image + "\n\nRest of note",
		"![A private photo][photo]\n\nRest of note\n\n[photo]: <" + target + ">",
	} {
		page := string(publicSharePage(source, "en"))
		if !strings.Contains(page, "A private photo") || !strings.Contains(page, "Rest of note") ||
			strings.Contains(page, "djhx:attachment") || strings.Contains(page, digest) ||
			strings.Contains(page, "w=640") || strings.Contains(page, "h=480") || strings.Contains(page, "<img") {
			t.Fatal("public page leaked private attachment metadata or lost reader text")
		}
	}
	for _, privateTarget := range []string{target, strings.Replace(target, "djhx:", "djhx&#58;", 1), strings.Replace(target, "djhx:", "djhx\\:", 1)} {
		source := "![A private photo][photo]\n\n[photo]: <" + privateTarget + ">\n\n" +
			strings.Repeat("<", shareMarkdownMarkers+1)
		page := string(publicSharePage(source, "en"))
		if !strings.Contains(page, "<title>Untitled</title>") ||
			!strings.Contains(page, "too complex to preview") || strings.Contains(page, digest) ||
			strings.Contains(page, "A private photo") {
			t.Fatal("complex public preview includes source or private image identifiers")
		}
	}
}

func TestShareWriteValidationAndPilot(t *testing.T) {
	env := setup(t)
	a := env.account(t, "pilot_alice")
	b := env.account(t, "pilot_bob")
	api, err := New(env.store, Config{Epoch: env.epoch, DevHTTP: true, ShareOrigin: "https://shares.example.test", ShareUsers: []string{a.UserID}})
	if err != nil {
		t.Fatal(err)
	}
	list := "/v1/shares"
	if shareRequest(t, api, http.MethodGet, list, b, nil).Code != 404 ||
		shareRequest(t, env.api, http.MethodGet, list, a, nil).Code != 404 {
		t.Fatal("disabled share management available")
	}
	stale := a
	stale.Epoch = uuid()
	if shareRequest(t, api, http.MethodGet, list, stale, nil).Code != 409 {
		t.Fatal("old epoch accepted")
	}
	id := uuid()
	body := `{"action":"create","request_id":"` + uuid() + `","expected_note_rev":"1","expected_version":"0"`
	for _, extra := range []string{`,"action":"rotate"}`, `,"Extra":1}`, `,"expires_in":null}`, `,"expires_in":1}`} {
		if w := shareRequest(t, api, http.MethodPost, "/v1/notes/"+id+"/share", a, []byte(body+extra)); w.Code != 400 {
			t.Fatalf("invalid request accepted (status %d)", w.Code)
		}
	}
}

func TestShareTransactionExpiryAndRecovery(t *testing.T) {
	ctx := context.Background()
	env := setup(t)
	session := env.account(t, "share_rollback")
	a := env.identity(t, session)
	id := uuid()
	note := Operation{uuid(), id, "0", "fixture", false}
	if _, _, err := env.store.push(ctx, a, note); err != nil {
		t.Fatal(err)
	}
	epoch := env.epoch
	base := "https://shares.example.test"
	create := shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1", TTL: 86400}
	first, err := env.store.shareApply(ctx, a, id, epoch, base, create)
	if err != nil {
		t.Fatal(err)
	}
	firstPath, _ := url.Parse(first.Share.URL)
	firstToken := strings.TrimPrefix(firstPath.Path, "/s/")
	backup := filepath.Join(t.TempDir(), "restored.db")
	if err = env.store.Backup(ctx, backup); err != nil {
		t.Fatal(err)
	}
	rotate := shareWrite{Action: "rotate", ID: uuid(), Version: "1", NoteRev: "1", TTL: 86400}
	env.store.failpoint = func(point string) error {
		if point == "share_before_commit" || point == "after_note" {
			return errors.New("synthetic failure")
		}
		return nil
	}
	if _, err = env.store.shareApply(ctx, a, id, epoch, base, rotate); err == nil {
		t.Fatal("rotation failure did not roll back")
	}
	deletion := Operation{uuid(), id, "1", "fixture", true}
	if _, _, err = env.store.push(ctx, a, deletion); err == nil {
		t.Fatal("delete failure did not roll back")
	}
	if _, _, err = env.store.sharedContent(ctx, firstToken, epoch, false); err != nil {
		t.Fatal("rollback lost original grant")
	}
	env.store.failpoint = nil
	var wg sync.WaitGroup
	results := make(chan shareState, 2)
	for range 2 {
		op := rotate
		op.ID = uuid()
		wg.Go(func() {
			state, err := env.store.shareApply(ctx, a, id, epoch, base, op)
			if err == nil {
				results <- state
			}
		})
	}
	wg.Wait()
	if len(results) != 1 {
		t.Fatal("rotation did not have exactly one winner")
	}
	state := <-results
	rotatedURL, _ := url.Parse(state.Share.URL)
	rotatedToken := strings.TrimPrefix(rotatedURL.Path, "/s/")
	if _, _, err = env.store.push(ctx, a, Operation{uuid(), id, "1", "edited", false}); err != nil {
		t.Fatal(err)
	}
	if result, _, err := env.store.push(ctx, a, Operation{uuid(), id, "1", "stale", true}); err != nil || result.Status != "conflict" {
		t.Fatal("stale delete failed to preserve conflicted content", err)
	}
	deletion.BaseRev = "2"
	if _, _, err = env.store.sharedContent(ctx, rotatedToken, epoch, false); err != nil {
		t.Fatal("stale deletion revoked an unchanged note")
	}
	if result, _, err := env.store.push(ctx, a, deletion); err != nil || result.Status != "accepted" {
		t.Fatalf("authoritative delete failed: %v", err)
	} else if result, _, err = env.store.push(ctx, a, Operation{uuid(), id, result.Rev, "restored", false}); err != nil || result.Status != "accepted" {
		t.Fatalf("restore failed: %v", err)
	}
	if _, _, err := env.store.sharedContent(ctx, rotatedToken, epoch, false); err == nil {
		t.Fatal("restore brought back cleared share")
	}
	restored, err := Open(backup)
	if err != nil {
		t.Fatal(err)
	}
	defer func() { _ = restored.Close() }()
	if _, _, err := restored.sharedContent(ctx, firstToken, uuid(), false); err == nil {
		t.Fatal("old epoch grant survived backup restore")
	}
	expires, err := time.Parse(time.RFC3339, first.Share.ExpiresAt)
	if err != nil {
		t.Fatal(err)
	}
	restored.now = func() time.Time { return expires }
	if _, _, err := restored.sharedContent(ctx, firstToken, epoch, false); err == nil {
		t.Fatal("expiry boundary allowed")
	}
	if n, err := restored.CleanShares(ctx, epoch); n != 1 || err != nil {
		t.Fatal("bounded cleanup did not remove the expired credential")
	}
}
