package memo

import (
	"context"
	"errors"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"syscall"
)

// BackupAttachmentsOffline creates a new paired archive from an existing schema
// 3 database. The exclusive service epoch lock and attachment-root lock must
// both be obtainable. The operator must stop every other writer and pass the
// exact paths used by the service. This never initializes or upgrades a database.
func BackupAttachmentsOffline(ctx context.Context, database, epochFile, blobs, destination string) error {
	if runtime.GOOS != "linux" || !filepath.IsAbs(database) || !filepath.IsAbs(epochFile) || !filepath.IsAbs(blobs) || !filepath.IsAbs(destination) {
		return errors.New("offline attachment backup requires absolute Linux paths")
	}
	epochInfo, err := os.Lstat(epochFile)
	if err != nil || !epochInfo.Mode().IsRegular() || epochInfo.Mode().Perm() != 0600 {
		return errors.New("offline backup requires an existing private service epoch file")
	}
	lock, err := LockEpoch(epochFile)
	if err != nil {
		return err
	}
	defer func() { reportCleanupError(lock.Close()) }()
	if _, err = LoadEpoch(epochFile, true); err != nil {
		return err
	}
	root, rootLock, err := lockAttachmentFiles(blobs)
	if err != nil {
		return err
	}
	a := &attachmentLab{root: root, rootLock: rootLock}
	defer a.close()
	store, err := openStoreMode(database, true, attachmentSchemaVersion)
	if err != nil {
		return err
	}
	defer func() { reportCleanupError(store.Close()) }()
	return backupAttachmentLab(ctx, store, a, destination)
}

// VerifyAttachmentBackup checks an immutable paired archive after decryption or
// transfer; it never opens the archive database for writing.
func VerifyAttachmentBackup(ctx context.Context, archive string) error {
	if runtime.GOOS != "linux" || !filepath.IsAbs(archive) {
		return errors.New("verify requires an absolute Linux archive path")
	}
	return verifyAttachmentLabBackup(ctx, archive)
}

// RestoreAttachmentsOffline verifies and copies an archive into a NEW directory.
// It never replaces any existing data or epoch. Only a destination with a
// complete ready marker may be used in a subsequent, separately authorized cutover.
func RestoreAttachmentsOffline(ctx context.Context, archive, destination string) (err error) {
	if runtime.GOOS != "linux" || !filepath.IsAbs(archive) || !filepath.IsAbs(destination) {
		return errors.New("restore requires absolute Linux paths")
	}
	manifest, err := inspectAttachmentArchive(ctx, archive)
	if err != nil {
		return err
	}
	parent, err := filepath.EvalSymlinks(filepath.Dir(destination))
	if err != nil {
		return err
	}
	destination = filepath.Join(parent, filepath.Base(destination))
	if err = os.Mkdir(destination, 0700); err != nil {
		return err
	}
	complete := false
	defer func() {
		if !complete {
			reportCleanupError(os.RemoveAll(destination))
		}
	}()

	input, err := openPrivateArchiveDir(archive)
	if err != nil {
		return err
	}
	err = copyArchiveDB(ctx, input, destination)
	finishRead(input, &err)
	if err != nil {
		return err
	}
	// Verify the target copy, not just the original database checked earlier.
	copied, err := attachmentArchiveDB(ctx, destination)
	if err != nil {
		return err
	}
	if copied.DatabaseDigest != manifest.DatabaseDigest || copied.RootID != manifest.RootID || !slices.Equal(copied.Objects, manifest.Objects) {
		return errors.New("restored database does not match the verified archive")
	}
	// Finish all source reads before publishing restore.ready.
	if err = restoreArchiveBlobs(ctx, archive, destination, manifest); err != nil {
		return err
	}
	if err = ctx.Err(); err != nil {
		return err
	}
	epoch := filepath.Join(destination, "runtime", "epoch")
	lock, err := LockEpoch(epoch)
	if err != nil {
		return err
	}
	defer func() { reportCleanupError(lock.Close()) }()
	if _, err = RotateEpoch(epoch); err != nil {
		return err
	}
	if err = durableArchiveFile(filepath.Join(destination, "restore.ready"), []byte("djhx-memo attachment restore v1\n")); err != nil {
		return err
	}
	for _, dir := range []string{destination, parent} {
		if err = syncArchivePath(dir); err != nil {
			return err
		}
	}
	complete = true
	return nil
}

func restoreArchiveBlobs(ctx context.Context, archive, destination string, manifest attachmentArchive) (err error) {
	root, err := openPrivateArchiveDir(filepath.Join(archive, archiveBlobs))
	if err != nil {
		return err
	}
	defer finishRead(root, &err)
	attachmentSource := &attachmentLab{root: root}
	destBlobs := filepath.Join(destination, archiveBlobs)
	if err = os.Mkdir(destBlobs, 0700); err != nil {
		return err
	}
	if err = durableArchiveFile(filepath.Join(destBlobs, ".attachment-root"), []byte(manifest.RootID)); err != nil {
		return err
	}
	for _, m := range manifest.Objects {
		if err = ctx.Err(); err != nil {
			return err
		}
		body, readErr := attachmentSource.check(attachmentObject{Digest: m.Digest, Size: m.Size, gen: m.Generation})
		if readErr != nil {
			return errors.New("verified archive object no longer matches during restore")
		}
		if err = durableArchiveFile(filepath.Join(destBlobs, "blob-"+m.Generation), body); err != nil {
			return err
		}
	}
	return syncArchivePath(destBlobs)
}

func copyArchiveDB(ctx context.Context, root *os.Root, destination string) (err error) {
	f, err := privateArchiveInput(root, archiveDB)
	if err != nil {
		return err
	}
	defer finishRead(f, &err)
	out, err := os.OpenFile(filepath.Join(destination, archiveDB), os.O_CREATE|os.O_EXCL|os.O_WRONLY|syscall.O_NOFOLLOW, 0600)
	if err != nil {
		return err
	}
	_, err = io.Copy(out, archiveContextReader{ctx, f})
	if err == nil {
		err = out.Sync()
	}
	return errors.Join(err, out.Close())
}
