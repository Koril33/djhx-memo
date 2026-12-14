package memo

import (
	"bytes"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"
)

func TestSharedImageGrantBoundToCurrentNoteAndGeneration(t *testing.T) {
	s, cfg, a, b, _, _, _ := labStore(t)
	cfg.AttachmentsDir = filepath.Join(t.TempDir(), "pictures")
	cfg.AttachmentsUsers = []string{"all"}
	cfg.AttachmentsUploadsEnabled = true
	cfg.ShareOrigin = "https://share.example.test"
	env := attachEnv(t, s, cfg)
	png, _ := attachmentExamples(t)
	path, d := imagePath(png)
	id := uuid()
	body := "![][p]\n\n[p]: djhx:attachment/sha256/" + d
	for _, u := range []Session{a, b} {
		env.push(t, u, Operation{uuid(), id, "0", body, false})
	}
	op := shareWrite{Action: "create", ID: uuid(), Version: "0", NoteRev: "1"}
	first := apiShare(t, env.api, a, id, op)
	other := apiShare(t, env.api, b, id, op)
	page := func(link string) string { return sharePageRequest(t, env.api, "GET", link).Body.String() }
	if strings.Contains(page(first.Share.URL), "<img") {
		t.Fatal("missing upload rendered")
	}
	assertImageStatus(t, env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", png), 201)
	p := page(first.Share.URL)
	re := regexp.MustCompile(`src="(/s/[A-Za-z0-9]{12}/i/[a-f0-9]{32})"`)
	match := re.FindStringSubmatch(p)
	if len(match) != 2 || strings.Contains(p, d) || strings.Contains(page(other.Share.URL), "<img") {
		t.Fatal("public grant crossed scope or was not rendered")
	}
	image := match[1]
	m, err := attachmentMetadata(t.Context(), s.db, a.UserID, d)
	if err != nil {
		t.Fatal(err)
	}
	f := filepath.Join(cfg.AttachmentsDir, "blob-"+m.gen)
	if err = os.Rename(f, f+".held"); err != nil {
		t.Fatal(err)
	}
	if !strings.Contains(page(first.Share.URL), `alt="[Image unavailable]"`) || sharePageRequest(t, env.api, "GET", image).Code != 404 {
		t.Fatal("unreadable empty-alt object")
	}
	if err = os.Rename(f+".held", f); err != nil {
		t.Fatal(err)
	}
	get := sharePageRequest(t, env.api, "GET", image)
	if get.Code != 200 || !bytes.Equal(get.Body.Bytes(), png) || get.Header().Get("Cache-Control") != "no-store" {
		t.Fatal("public bytes mismatch")
	}
	if h := sharePageRequest(t, env.api, "HEAD", image); h.Code != 200 || h.Body.Len() != 0 {
		t.Fatal("HEAD mismatch")
	}
	// Saturate the public image lanes, not the account's private verification slots.
	for range cap(env.api.shares.images) {
		env.api.shares.images <- struct{}{}
	}
	if sharePageRequest(t, env.api, "GET", image).Code != 503 {
		t.Fatal("unbounded public lanes")
	}
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 200)
	for range cap(env.api.shares.images) {
		<-env.api.shares.images
	}
	env.api.cfg.ShareTextOnly = true
	if strings.Contains(page(first.Share.URL), "<img") || sharePageRequest(t, env.api, "HEAD", image).Code != 404 {
		t.Fatal("text-only switch did not fence image")
	}
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 200)
	env.api.cfg.ShareTextOnly = false
	env.push(t, a, Operation{uuid(), id, "1", "`" + body + "`\n\nremoved", false})
	if sharePageRequest(t, env.api, "GET", image).Code != 404 {
		t.Fatal("removed reference authorized")
	}
	env.push(t, a, Operation{uuid(), id, "2", body, false})
	// Reconstruct the actual v6 table/ledger with persisted token, expiry and receipt.
	if _, err := s.db.Exec(dropAdminFixture + `ALTER TABLE devices DROP COLUMN hidden_at; ALTER TABLE note_share_states DROP COLUMN image_grant; DELETE FROM schema_migrations WHERE version>=7; PRAGMA user_version=6`); err != nil {
		t.Fatal(err)
	}
	if err := s.initialize(); err != nil {
		t.Fatal(err)
	}
	original := apiShare(t, env.api, a, id, op)
	if original.Share == nil || *original.Share != *first.Share {
		t.Fatal("migration changed existing URL or expiry")
	}
	if strings.Contains(page(first.Share.URL), "<img") || sharePageRequest(t, env.api, "HEAD", image).Code != 404 {
		t.Fatal("text-only grant gained an image")
	}
	u, _ := url.Parse(first.Share.URL)
	second := apiShare(t, env.api, a, id, shareWrite{Action: "rotate", ID: uuid(), Version: first.Version, NoteRev: "3"})
	if !strings.Contains(page(second.Share.URL), "<img") || sharePageRequest(t, env.api, "GET", u.Path).Code != 404 || sharePageRequest(t, env.api, "GET", image).Code != 404 {
		t.Fatal("rotation did not fence both routes")
	}
}
