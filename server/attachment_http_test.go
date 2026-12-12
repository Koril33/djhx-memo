package memo

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"runtime"
	"sort"
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

type imageResponse struct {
	status int
	body   []byte
	header http.Header
	err    error
}

func (e *testEnv) imageRequest(method, path, token, epoch, mime string, body []byte, headers ...[2]string) imageResponse {
	var reader io.Reader
	if body != nil {
		reader = bytes.NewReader(body)
	}
	r, err := http.NewRequest(method, e.http.URL+path, reader)
	if err != nil {
		return imageResponse{err: err}
	}
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	if epoch != "" {
		r.Header.Set(attachmentEpochHeader, epoch)
	}
	if mime != "" {
		r.Header.Set("Content-Type", mime)
	}
	r.Header.Set("X-Memo-Protocol", "2")
	for _, h := range headers {
		r.Header.Set(h[0], h[1])
	}
	resp, err := e.http.Client().Do(r)
	if err != nil {
		return imageResponse{err: err}
	}
	raw, err := io.ReadAll(resp.Body)
	return imageResponse{resp.StatusCode, raw, resp.Header, errors.Join(err, resp.Body.Close())}
}

func imagePath(data []byte) (string, string) {
	digest := sha256.Sum256(data)
	hex := hex.EncodeToString(digest[:])
	return attachmentPrefix + "/sha256/" + hex, hex
}

func assertImageStatus(t *testing.T, got imageResponse, want int) {
	t.Helper()
	if got.err != nil || got.status != want {
		t.Fatalf("status %d, want %d (transport error: %v)", got.status, want, got.err)
	}
	if got.header.Get("Cache-Control") != "no-store" || got.header.Get("X-Request-ID") == "" {
		t.Fatal("missing privacy or request headers")
	}
}

func attachEnv(t *testing.T, s *Store, cfg Config) *testEnv {
	t.Helper()
	api, err := New(s, cfg)
	if err != nil {
		t.Fatal(err)
	}
	server := httptest.NewServer(api.Handler())
	server.Client().Timeout = 5 * time.Second
	t.Cleanup(func() { server.Close(); _ = api.Shutdown(context.Background()) })
	return &testEnv{s, api, server, cfg.Epoch}
}

func labStore(t *testing.T) (*Store, Config, Session, Session, Session, string, string) {
	t.Helper()
	if runtime.GOOS != "linux" {
		t.Skip("attachment lab uses Linux hard links and directory fsync")
	}
	dbPath := filepath.Join(t.TempDir(), "text.sqlite")
	base, err := Open(dbPath)
	if err != nil {
		t.Fatal(err)
	}
	cfg := Config{Epoch: uuid(), DevHTTP: true, RegisterAttempts: 100}
	before := attachEnv(t, base, cfg)
	a := before.account(t, "image-pilot-a")
	b := before.account(t, "image-pilot-b")
	c := before.account(t, "image-pilot-c")
	id := uuid()
	before.push(t, a, Operation{OpID: uuid(), NoteID: id, BaseRev: "0", Content: "before binding object root"})
	before.http.Close()
	if err = base.Close(); err != nil {
		t.Fatal(err)
	}
	s, err := openStore(dbPath, true)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = s.Close() })
	return s, cfg, a, b, c, id, dbPath
}

func TestAttachmentLabHTTPAndSchemaIsolation(t *testing.T) {
	s, cfg, a, b, c, noteID, dbPath := labStore(t)
	root := filepath.Join(t.TempDir(), "blobs")
	snapshots := cfg
	snapshots.BootstrapDir = filepath.Join(t.TempDir(), "bootstrap")
	snapshots.BootstrapUsers = []string{a.UserID, c.UserID}
	snapshots.attachmentLab = &attachmentLabConfig{dir: root, users: []string{a.UserID, b.UserID}}
	env := attachEnv(t, s, snapshots)
	if duplicate, err := New(s, Config{Epoch: cfg.Epoch, DevHTTP: true, attachmentLab: snapshots.attachmentLab}); err == nil {
		_ = duplicate.Shutdown(context.Background())
		t.Fatal("a second listener took a live root")
	}
	plainStore, err := Open(dbPath)
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, plainStore)
	if err := plainStore.Backup(context.Background(), filepath.Join(t.TempDir(), "db-only-plain.sqlite")); err == nil {
		t.Fatal("ordinary backup ignored the paired object root")
	}
	if err := s.Backup(context.Background(), filepath.Join(t.TempDir(), "db-only.sqlite")); err == nil {
		t.Fatal("backup claimed success without attachment files")
	}
	if _, err := New(s, Config{Epoch: cfg.Epoch, attachmentLab: snapshots.attachmentLab}); err == nil {
		t.Fatal("production HTTP accepted the lab setting")
	}
	for _, tc := range []struct {
		who                  Session
		wantAttachment, snap bool
	}{{a, true, true}, {b, true, false}, {c, false, true}} {
		code, raw, _ := env.request("GET", "/v1/sync/status", tc.who.Token, nil)
		if code != 200 || bytes.Contains(raw, []byte("attachments_v1")) != tc.wantAttachment || bytes.Contains(raw, []byte("bootstrap_snapshot_v1")) != tc.snap {
			t.Fatal("wrong capability combination")
		}
	}
	plain := attachEnv(t, s, cfg)
	status, raw, _ := plain.request("GET", "/v1/sync/status", a.Token, nil)
	if status != 200 || bytes.Contains(raw, []byte("capabilities")) {
		t.Fatal("default server advertised an experimental capability")
	}
	p, _ := attachmentExamples(t)
	path, digest := imagePath(p)
	assertImageStatus(t, plain.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("GET", path, c.Token, cfg.Epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, uuid(), "", nil), 409)
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, "", "", nil), 400)
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil, [2]string{"X-Memo-Protocol", "1"}), 426)
	assertImageStatus(t, env.imageRequest("GET", path+"?", a.Token, cfg.Epoch, "", nil), 400)
	missing := env.imageRequest("HEAD", path, a.Token, cfg.Epoch, "", nil)
	assertImageStatus(t, missing, 404)
	if len(missing.body) != 0 || missing.header.Get("X-Memo-Error-Code") != "NOT_FOUND" {
		t.Fatal("invalid HEAD error envelope")
	}
	assertImageStatus(t, env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/jpeg", p), 415)
	wrong, _ := imagePath([]byte("unrelated"))
	assertImageStatus(t, env.imageRequest("PUT", wrong, a.Token, cfg.Epoch, "image/png", p), 422)
	created := env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", p)
	assertImageStatus(t, created, 201)
	assertImageStatus(t, env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", p), 200)
	status, raw, _ = env.request("GET", "/v1/sync/pull?cursor=0&epoch="+cfg.Epoch, a.Token, nil)
	if status != 200 || !bytes.Contains(raw, []byte(noteID)) || !bytes.Contains(raw, []byte(`"next_cursor":"1"`)) {
		t.Fatal("text cursor or original note changed after upload")
	}
	got := env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil, [2]string{"Range", "bytes=0-1"})
	assertImageStatus(t, got, 200)
	if !bytes.Equal(got.body, p) || got.header.Get(attachmentEpochHeader) != cfg.Epoch || got.header.Get("X-Attachment-Height") != "3" {
		t.Fatal("invalid published body or metadata")
	}
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil, [2]string{"If-None-Match", "*"}), 400)
	assertImageStatus(t, env.imageRequest("GET", path, b.Token, cfg.Epoch, "", nil), 404)
	check := []byte(`{"digests":["` + digest + `"]}`)
	for _, tc := range []struct {
		who  Session
		want bool
	}{{a, true}, {b, false}} {
		res := env.imageRequest("POST", attachmentPrefix+"/exists", tc.who.Token, cfg.Epoch, "application/json", check)
		assertImageStatus(t, res, 200)
		if bytes.Contains(res.body, []byte(digest)) != tc.want {
			t.Fatal("existence check not scoped")
		}
	}
	assertImageStatus(t, env.imageRequest("POST", attachmentPrefix+"/exists", a.Token, cfg.Epoch, "application/json", []byte(`{"digests":[],"digests":[]}`)), 400)
	// Damage the exact fixture generation. A GET detects same-size damage;
	// after this HEAD reports missing and the same digest can be repaired.
	m, err := attachmentMetadata(context.Background(), s.db, a.UserID, digest)
	if err != nil {
		t.Fatal(err)
	}
	if err = os.WriteFile(filepath.Join(root, "blob-"+m.gen), make([]byte, len(p)), 0600); err != nil {
		t.Fatal(err)
	}
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("HEAD", path, a.Token, cfg.Epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", p), 201)
	// Retained corrupt generations are intentionally not swept by this lab.
	m2, err := attachmentMetadata(context.Background(), s.db, a.UserID, digest)
	if err != nil || m2.bad || m2.gen == m.gen {
		t.Fatal("repaired bytes did not create a fresh generation")
	}
	env.http.Close()
	_ = env.api.Shutdown(context.Background())
	wrongRoot := cfg
	wrongRoot.attachmentLab = &attachmentLabConfig{dir: filepath.Join(t.TempDir(), "other"), users: []string{a.UserID}}
	if api, err := New(s, wrongRoot); err == nil {
		_ = api.Shutdown(context.Background())
		t.Fatal("database accepted a different blob root")
	}
	paused := cfg
	paused.attachmentLab = &attachmentLabConfig{dir: root, users: []string{a.UserID}, paused: true}
	reopened := attachEnv(t, s, paused)
	assertImageStatus(t, reopened.imageRequest("GET", path, a.Token, cfg.Epoch, "", nil), 200)
	assertImageStatus(t, reopened.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", p), 503)
	assertImageStatus(t, reopened.imageRequest("POST", attachmentPrefix+"/gc", a.Token, cfg.Epoch, "application/json", []byte(`{"dry_run":true,"ignore_grace":false}`)), 503)
}

type faultyStage struct {
	*os.File
	fault  string
	closes int
}

func (f *faultyStage) Seek(offset int64, whence int) (int64, error) {
	if f.fault == "trailing" {
		if _, err := f.Write([]byte{0}); err != nil {
			return 0, err
		}
	}
	return f.File.Seek(offset, whence)
}

func (f *faultyStage) Read(p []byte) (int, error) {
	n, err := f.File.Read(p)
	if n > 0 && f.fault == "readback" {
		p[0] ^= 1
	}
	return n, err
}

func (f *faultyStage) Sync() error {
	if f.fault == "sync" {
		return errors.New("synthetic sync failure")
	}
	return f.File.Sync()
}

func (f *faultyStage) Close() error {
	f.closes++
	if err := f.File.Close(); err != nil {
		return err
	}
	if f.fault == "close" {
		return errors.New("synthetic delayed write failure")
	}
	return nil
}

func TestAttachmentStageFailuresBlockPublication(t *testing.T) {
	p, _ := attachmentExamples(t)
	_, digest := imagePath(p)
	for _, tc := range []struct{ fault, want string }{
		{"readback", "SERVER_BUSY"},
		{"trailing", "SERVER_BUSY"},
		{"sync", "ATTACHMENT_STORAGE_FULL"},
		{"close", "ATTACHMENT_STORAGE_FULL"},
		{"", ""},
	} {
		file, err := os.CreateTemp(t.TempDir(), "stage-")
		if err != nil {
			t.Fatal(err)
		}
		stage := &faultyStage{File: file, fault: tc.fault}
		m := attachmentObject{Size: int64(len(p)), Digest: digest, MIME: "image/png"}
		err = prepareAttachment(stage, bytes.NewReader(p), &m)
		if stage.closes != 1 {
			t.Fatalf("%s: stage closed %d times", tc.fault, stage.closes)
		}
		if tc.want == "" {
			if err != nil || m.Width != 2 || m.Height != 3 {
				t.Fatal("valid stage was not ready")
			}
		} else if err == nil || internal(err).Code != tc.want || !internal(err).Retryable {
			t.Fatalf("%s: expected retryable %s, got %v", tc.fault, tc.want, err)
		}
	}
}

func TestAttachmentBindingRejectsDoublePrefix(t *testing.T) {
	s, cfg, a, _, _, _, _ := labStore(t)
	root := filepath.Join(t.TempDir(), "blobs")
	cfg.attachmentLab = &attachmentLabConfig{dir: root, users: []string{a.UserID}}
	env := attachEnv(t, s, cfg)
	env.http.Close()
	if err := env.api.Shutdown(context.Background()); err != nil {
		t.Fatal(err)
	}
	name := filepath.Join(root, "blob-stage-"+uuid())
	if err := os.WriteFile(name, []byte("unrecognized"), 0600); err != nil {
		t.Fatal(err)
	}
	if api, err := New(s, cfg); err == nil {
		_ = api.Shutdown(context.Background())
		t.Fatal("accepted a doubly prefixed generation")
	}
	if _, err := os.Stat(name); err != nil {
		t.Fatal("unrecognized file was not preserved")
	}
}

func TestAttachmentShutdownDrainsBeforeUnlock(t *testing.T) {
	t.Run("upload-last", func(t *testing.T) { checkShutdownDrain(t, true) })
	t.Run("public-read-last", func(t *testing.T) { checkShutdownDrain(t, false) })
}

func checkShutdownDrain(t *testing.T, uploadLast bool) {
	s, cfg, a, _, _, _, _ := labStore(t)
	root := filepath.Join(t.TempDir(), "blobs")
	cfg.attachmentLab = &attachmentLabConfig{dir: root, users: []string{a.UserID}}
	p, _ := attachmentExamples(t)
	path, _ := imagePath(p)
	entered := make(chan struct{})
	release := make(chan struct{})
	s.failpoint = func(name string) error {
		if name == "attachment_before_publish" {
			close(entered)
			<-release
		}
		return nil
	}
	env := attachEnv(t, s, cfg)
	unblock := sync.OnceFunc(func() { close(release) })
	defer unblock()
	done := make(chan imageResponse, 1)
	go func() { done <- env.imageRequest("PUT", path, a.Token, cfg.Epoch, "image/png", p) }()
	select {
	case <-entered:
	case <-time.After(3 * time.Second):
		t.Fatal("did not reach publication barrier")
	}
	lab := env.api.attachments
	if !lab.beginPublicRead() {
		t.Fatal("public image reader was refused before shutdown")
	}
	if err := env.api.Shutdown(t.Context()); err != nil {
		t.Fatal(err)
	}
	if lab.beginPublicRead() || lab.slot(a.UserID) {
		t.Fatal("shutdown admitted another reader")
	}
	assertLocked := func() {
		t.Helper()
		if dir, lock, err := lockAttachmentFiles(root); err == nil {
			checkClose(t, dir)
			checkClose(t, lock)
			t.Fatal("attachment lock released during active request")
		}
	}
	assertLocked()
	if uploadLast {
		lab.endPublicRead()
		assertLocked()
	}
	unblock()
	assertImageStatus(t, <-done, 503)
	env.http.Close()
	if !uploadLast {
		assertLocked()
		lab.endPublicRead()
	}
	if files, err := os.ReadDir(root); err != nil || len(files) != 2 {
		t.Fatal("shutdown left an unpublished stage or generation")
	}
	restarted := attachEnv(t, s, cfg)
	if restarted.api.attachments.bytes != 0 {
		t.Fatal("shutdown charged an unpublished image")
	}
	assertImageStatus(t, restarted.imageRequest("HEAD", path, a.Token, cfg.Epoch, "", nil), 404)
}

func TestAttachmentLabPublishFencesAndQuotas(t *testing.T) {
	s, cfg, a, b, _, _, _ := labStore(t)
	p, j := attachmentExamples(t)
	const png, jpeg = "image/png", "image/jpeg"
	// Both objects fit individually but not together. The first account uses
	// the same allowance independently of the second account.
	quota := max(len(p), len(j))
	root := filepath.Join(t.TempDir(), "blobs")
	cfg.attachmentLab = &attachmentLabConfig{dir: root, users: []string{a.UserID, b.UserID}, quota: int64(quota)}
	pathP, _ := imagePath(p)
	pathJ, _ := imagePath(j)
	entered := make(chan struct{}, 1)
	release := make(chan struct{})
	var block atomic.Bool
	block.Store(true)
	s.failpoint = func(name string) error {
		if name == "attachment_before_publish" {
			if block.Load() {
				entered <- struct{}{}
				<-release
			}
			return nil
		}
		return errors.New("unexpected hook")
	}
	env := attachEnv(t, s, cfg)
	first := make(chan imageResponse, 1)
	go func() { first <- env.imageRequest("PUT", pathP, a.Token, cfg.Epoch, png, p) }()
	select {
	case <-entered:
	case <-time.After(3 * time.Second):
		close(release)
		t.Fatal("upload did not hit the pre-publication barrier")
	}
	status, _, _ := env.request("POST", "/v1/auth/logout", a.Token, nil)
	close(release)
	if status != 204 {
		t.Fatal("failed to revoke upload session")
	}
	assertImageStatus(t, <-first, 401)
	block.Store(false)
	if files, err := os.ReadDir(root); err != nil || len(files) != 2 { // only binding and lock
		t.Fatal("rejected upload left an unnecessary generation")
	}
	results := make(chan imageResponse, 2)
	go func() { results <- env.imageRequest("PUT", pathP, b.Token, cfg.Epoch, png, p) }()
	go func() { results <- env.imageRequest("PUT", pathJ, b.Token, cfg.Epoch, jpeg, j) }()
	x, y := <-results, <-results
	outcomes := []int{x.status, y.status}
	sort.Ints(outcomes)
	if x.err != nil || y.err != nil || outcomes[0] != 201 || outcomes[1] != 403 {
		t.Fatalf("byte quota was not enforced at commit: %v", outcomes)
	}
	var stored int
	if err := s.db.QueryRow("SELECT COUNT(*) FROM attachment_objects").Scan(&stored); err != nil || stored != 1 {
		t.Fatal("unexpected number of published generations")
	}
	res := env.imageRequest("GET", attachmentPrefix+"/limits", b.Token, cfg.Epoch, "", nil)
	assertImageStatus(t, res, 200)
	var lim struct {
		Stored int `json:"stored_bytes"`
	}
	if json.Unmarshal(res.body, &lim) != nil || lim.Stored <= 0 || lim.Stored > quota {
		t.Fatal("invalid logical usage after concurrent inserts")
	}
}
