package memo

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func TestAutoGCOfflineGraceIsolationAndCrashReplay(t *testing.T) {
	ctx := context.Background()
	s, cfg, a, b, _, _, dbPath := labStore(t)
	work := t.TempDir()
	root := filepath.Join(work, "objects")
	ep := filepath.Join(work, "epoch")
	lock, err := LockEpoch(ep)
	if err != nil {
		t.Fatal(err)
	}
	epoch, err := RotateEpoch(ep)
	if err != nil {
		t.Fatal(err)
	}
	cfg.Epoch = epoch
	cfg.AttachmentsDir = root
	cfg.AttachmentsUsers = []string{"all"}
	cfg.AttachmentsUploadsEnabled = true
	env := attachEnv(t, s, cfg)
	if err = env.api.RecordGCInstance(ep); err != nil {
		t.Fatal(err)
	}
	png, _ := attachmentExamples(t)
	path, digest := imagePath(png)
	for _, u := range []Session{a, b} {
		assertImageStatus(t, env.imageRequest("PUT", path, u.Token, epoch, "image/png", png), 201)
	}
	body := "![protected](djhx:attachment/sha256/" + digest + ")"
	keep := uuid()
	env.push(t, a, Operation{OpID: uuid(), NoteID: keep, BaseRev: "0", Content: body})
	env.push(t, a, Operation{OpID: uuid(), NoteID: keep, BaseRev: "1", Content: body, Deleted: true})
	arc := filepath.Join(work, "paired")
	if _, _, e := CollectAttachmentsOffline(ctx, dbPath, ep, root, arc); e == nil {
		t.Fatal("live collection allowed")
	}
	if err = lock.Close(); err != nil {
		t.Fatal(err)
	}
	env.http.Close()
	if err = env.api.Shutdown(ctx); err != nil {
		t.Fatal(err)
	}
	if err = BackupAttachmentsOffline(ctx, dbPath, ep, root, arc); err != nil {
		t.Fatal(err)
	}
	// A portable archive copies the root ID, not the identity of the actual DB.
	arc2 := filepath.Join(work, "another-backup")
	if err = BackupAttachmentsOffline(ctx, dbPath, ep, root, arc2); err != nil {
		t.Fatal(err)
	}
	if _, _, err = CollectAttachmentsOffline(ctx, filepath.Join(arc, archiveDB), ep, root, arc2); err == nil || !strings.Contains(err.Error(), "instance binding mismatch") {
		t.Fatal("mixed DB and live object root not rejected at binding")
	}
	// The public entry takes both locks, rejects unsafe input and never initializes missing data.
	if _, _, err = CollectAttachmentsOffline(ctx, dbPath, ep, root, arc); err != nil {
		t.Fatal(err)
	}
	if _, _, err = CollectAttachmentsOffline(ctx, dbPath, ep, filepath.Join(arc, archiveBlobs), arc); err == nil {
		t.Fatal("collection on the backup accepted")
	}
	clock := time.Now().UTC()
	var since int64
	if err = s.db.QueryRow("SELECT since_ms FROM attachment_gc_observations WHERE user_id=?", b.UserID).Scan(&since); err != nil {
		t.Fatal(err)
	}
	clock = time.UnixMilli(since).UTC()
	run := func(at time.Time, source string) (int, int, error) {
		r, l, e := lockAttachmentFiles(root)
		if e != nil {
			t.Fatal(e)
		}
		lab := &attachmentLab{root: r, rootLock: l}
		defer lab.close()
		return s.collectOffline(ctx, lab, epoch, source, at)
	}
	check := func(at time.Time, marked, retired int) {
		m, r, e := run(at, arc)
		if e != nil || m != marked || r != retired {
			t.Fatalf("GC result %d/%d (%v), wanted %d/%d", m, r, e, marked, retired)
		}
	}
	check(clock.Add(gcGrace-time.Millisecond), 0, 0)
	// Re-add and remove B's reference between scans. The interrupted observation cannot be reused.
	env = attachEnv(t, s, cfg)
	temp := uuid()
	env.push(t, b, Operation{OpID: uuid(), NoteID: temp, BaseRev: "0", Content: body})
	env.push(t, b, Operation{OpID: uuid(), NoteID: temp, BaseRev: "1", Content: "reference removed"})
	env.http.Close()
	if err = env.api.Shutdown(ctx); err != nil {
		t.Fatal(err)
	}
	check(clock.Add(gcGrace), 1, 0)
	// Missing index must invalidate old observations, not merely skip one run.
	if _, err = s.db.Exec("DELETE FROM attachment_note_index WHERE user_id=? AND note_id=?", b.UserID, temp); err != nil {
		t.Fatal(err)
	}
	check(clock.Add(2*gcGrace), 0, 0)
	if _, incomplete, e := s.RebuildAttachmentReferences(ctx); e != nil || incomplete != 0 {
		t.Fatal("index repair failed")
	}
	check(clock.Add(3*gcGrace), 1, 0)
	// A normal edit can repair the index before the next scan, too. Its OLD
	// revision must be checked even when the new body contains no digest.
	if _, err = s.db.Exec("DELETE FROM attachment_note_index WHERE user_id=? AND note_id=?", b.UserID, temp); err != nil {
		t.Fatal(err)
	}
	env = attachEnv(t, s, cfg)
	edited := env.push(t, b, Operation{OpID: uuid(), NoteID: temp, BaseRev: "2", Content: "still no reference"})
	if len(edited) != 1 || edited[0].Status != "accepted" {
		t.Fatal("repair edit not accepted")
	}
	env.http.Close()
	if err = env.api.Shutdown(ctx); err != nil {
		t.Fatal(err)
	}
	clock = clock.Add(gcGrace)
	check(clock.Add(3*gcGrace), 1, 0)
	// Simulate physical unlink failure after logical retirement. A new upload may then reuse the digest but not the old generation.
	old, err := attachmentMetadata(ctx, s.db, b.UserID, digest)
	if err != nil {
		t.Fatal(err)
	}
	p := filepath.Join(root, "blob-"+old.gen)
	saved := filepath.Join(work, "held")
	if err = os.Rename(p, saved); err != nil {
		t.Fatal(err)
	}
	if err = os.Mkdir(p, 0700); err != nil {
		t.Fatal(err)
	}
	if _, _, err = run(clock.Add(4*gcGrace), arc); err == nil {
		t.Fatal("unsafe physical target removed")
	}
	if err = os.Remove(p); err != nil {
		t.Fatal(err)
	}
	if err = os.Rename(saved, p); err != nil {
		t.Fatal(err)
	}
	env = attachEnv(t, s, cfg)
	assertImageStatus(t, env.imageRequest("GET", path, a.Token, epoch, "", nil), 200)
	assertImageStatus(t, env.imageRequest("GET", path, b.Token, epoch, "", nil), 404)
	assertImageStatus(t, env.imageRequest("PUT", path, b.Token, epoch, "image/png", png), 201)
	fresh, err := attachmentMetadata(ctx, s.db, b.UserID, digest)
	if err != nil || fresh.gen == old.gen {
		t.Fatal("generation reused")
	}
	env.http.Close()
	if err = env.api.Shutdown(ctx); err != nil {
		t.Fatal(err)
	}
	if _, _, err = run(clock.Add(4*gcGrace+time.Second), work); err == nil {
		t.Fatal("invalid archive authorized unlink retry")
	}
	if _, err = os.Stat(p); err != nil {
		t.Fatal("unexpected unlink on invalid archive")
	}
	check(clock.Add(4*gcGrace+time.Second), 0, 0)
	if _, err = os.Stat(p); !errors.Is(err, os.ErrNotExist) {
		t.Fatal("retired generation remains")
	}
	if _, err = os.Stat(filepath.Join(root, "blob-"+fresh.gen)); err != nil {
		t.Fatal("fresh generation lost")
	}
	if err = VerifyAttachmentBackup(ctx, arc); err != nil {
		t.Fatal("collection damaged the archive")
	}
}
