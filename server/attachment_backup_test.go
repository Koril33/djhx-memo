package memo

import (
	"bytes"
	"context"
	"os"
	"path/filepath"
	"testing"
)

func TestAttachmentLabPairedBackupRestore(t *testing.T) {
	ctx := context.Background()
	s, cfg, owner, _, _, _, _ := labStore(t)
	live := filepath.Join(t.TempDir(), "live-blobs")
	cfg.attachmentLab = &attachmentLabConfig{dir: live, users: []string{owner.UserID}}
	env := attachEnv(t, s, cfg)
	png, _ := attachmentExamples(t)
	path, digest := imagePath(png)
	assertImageStatus(t, env.imageRequest("PUT", path, owner.Token, cfg.Epoch, "image/png", png), 201)
	body := "![fixture](djhx:attachment/sha256/" + digest + ")"
	env.push(t, owner, Operation{OpID: uuid(), NoteID: uuid(), BaseRev: "0", Content: body})
	env.http.Close() // No other listener or admin process is running on this store.
	backup := filepath.Join(t.TempDir(), "paired")
	if err := backupAttachmentLab(ctx, s, env.api.attachments, backup); err != nil {
		t.Fatal(err)
	}
	if err := verifyAttachmentLabBackup(ctx, backup); err != nil {
		t.Fatal(err)
	}
	if err := backupAttachmentLab(ctx, s, env.api.attachments, backup); err == nil {
		t.Fatal("replaced an existing successful backup")
	}
	m, err := attachmentMetadata(ctx, s.db, owner.UserID, digest)
	if err != nil {
		t.Fatal(err)
	}
	name := "blob-" + m.gen
	if err = os.Remove(filepath.Join(live, name)); err != nil {
		t.Fatal(err)
	}
	broken := filepath.Join(t.TempDir(), "missing-file")
	if err = backupAttachmentLab(ctx, s, env.api.attachments, broken); err == nil {
		t.Fatal("a SQLite-consistent snapshot with a missing file was accepted")
	}
	if _, err = os.Stat(broken); !os.IsNotExist(err) {
		t.Fatal("failed backup left an apparently complete destination")
	}
	if err = verifyAttachmentLabBackup(ctx, backup); err != nil {
		t.Fatal("later failure changed the known complete archive")
	}

	// Restore into a fresh directory from a verified immutable backup. The
	// archive itself is not opened read-write as the restored database.
	restore := t.TempDir()
	db := filepath.Join(restore, archiveDB)
	blobs := filepath.Join(restore, archiveBlobs)
	if err = os.Mkdir(blobs, 0700); err != nil {
		t.Fatal(err)
	}
	for _, rel := range []string{archiveDB, archiveBlobs + "/.attachment-root", archiveBlobs + "/" + name} {
		raw, err := os.ReadFile(filepath.Join(backup, rel))
		if err != nil || durableArchiveFile(filepath.Join(restore, rel), raw) != nil {
			t.Fatal("copy to restore target failed")
		}
	}
	oldEpoch := cfg.Epoch
	epochPath := filepath.Join(restore, "runtime", "epoch")
	lock, err := LockEpoch(epochPath)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = lock.Close() })
	cfg.Epoch, err = RotateEpoch(epochPath)
	if err != nil || cfg.Epoch == oldEpoch {
		t.Fatal("restore failed to rotate epoch")
	}
	s2, err := openStore(db, true)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { _ = s2.Close() })
	cfg.attachmentLab = &attachmentLabConfig{dir: blobs, users: []string{owner.UserID}}
	recovered := attachEnv(t, s2, cfg)
	assertImageStatus(t, recovered.imageRequest("GET", path, owner.Token, oldEpoch, "", nil), 409)
	image := recovered.imageRequest("GET", path, owner.Token, cfg.Epoch, "", nil)
	assertImageStatus(t, image, 200)
	status, raw, _ := recovered.request("GET", "/v1/sync/pull?cursor=0&epoch="+cfg.Epoch, owner.Token, nil)
	if status != 200 || !bytes.Contains(raw, []byte(body)) || !bytes.Equal(image.body, png) {
		t.Fatal("restored notes and attachment did not agree")
	}
	// Verification must also reject an archive damaged after creation.
	if err = os.Remove(filepath.Join(backup, archiveBlobs, name)); err != nil {
		t.Fatal(err)
	}
	if err = verifyAttachmentLabBackup(ctx, backup); err == nil {
		t.Fatal("missing bytes passed restore verification")
	}
}
