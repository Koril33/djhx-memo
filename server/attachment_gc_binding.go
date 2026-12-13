package memo

import (
	"bytes"
	"encoding/json"
	"errors"
	"io"
	"os"
	"path/filepath"
	"syscall"
)

const gcBindingName = ".attachment-gc-instance"

// root_id and generations survive a restore and cannot identify the live DB.
// The running listener records a separate witness in its locked object root;
// this file is deliberately NOT part of portable paired archives.
func gcBinding(database, epochFile, blobs, epoch string) ([]byte, error) {
	type fileID struct {
		Path          string
		Device, Inode uint64
	}
	parts := make([]fileID, 0, 5)
	for _, p := range []string{database, epochFile, blobs, epochFile + ".lock", filepath.Join(blobs, ".attachment-lab.lock")} {
		abs, err := filepath.Abs(p)
		if err != nil {
			return nil, err
		}
		real, err := filepath.EvalSymlinks(abs)
		if err != nil {
			return nil, errors.New("invalid GC instance paths")
		}
		st, err := os.Stat(real)
		if err != nil {
			return nil, err
		}
		v, ok := st.Sys().(*syscall.Stat_t)
		if !ok {
			return nil, errors.New("unsupported GC file identity")
		}
		parts = append(parts, fileID{real, uint64(v.Dev), v.Ino})
	}
	return json.Marshal(struct {
		Epoch string
		Files []fileID
	}{epoch, parts})
}

// RecordGCInstance binds maintenance to the DB and object root actually open
// in this server. The caller must hold the serve lock on epochFile.
func (s *Server) RecordGCInstance(epochFile string) error {
	if s.attachments == nil {
		return nil
	}
	var path string
	if err := s.store.db.QueryRow("SELECT file FROM pragma_database_list WHERE name='main'").Scan(&path); err != nil {
		return err
	}
	a := s.attachments
	raw, err := gcBinding(path, epochFile, a.root.Name(), s.cfg.Epoch)
	if err != nil {
		return err
	}
	tmp := gcBindingName + ".next"
	// Only the listener holding the object-root lock writes this fixed scratch slot.
	if err = a.root.Remove(tmp); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	f, err := a.root.OpenFile(tmp, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if err != nil {
		return err
	}
	renamed := false
	defer func() {
		if renamed {
			return
		}
		if cleanup := a.root.Remove(tmp); !errors.Is(cleanup, os.ErrNotExist) {
			reportCleanupError(cleanup)
		}
	}()
	_, err = f.Write(raw)
	if err == nil {
		err = f.Sync()
	}
	closed := f.Close()
	if err != nil {
		reportCleanupError(closed)
		return err
	}
	if closed != nil {
		return closed
	}
	if err = a.root.Rename(tmp, gcBindingName); err != nil {
		return err
	}
	renamed = true
	return a.syncDir()
}
func verifyGCInstance(a *attachmentLab, database, epochFile, epoch string) (err error) {
	expected, err := gcBinding(database, epochFile, a.root.Name(), epoch)
	if err != nil {
		return err
	}
	f, err := privateArchiveInput(a.root, gcBindingName)
	if err != nil {
		return errors.New("missing live GC instance binding")
	}
	defer finishRead(f, &err)
	raw, err := io.ReadAll(io.LimitReader(f, int64(len(expected)+1)))
	if err != nil || !bytes.Equal(raw, expected) {
		return errors.New("GC instance binding mismatch")
	}
	return nil
}
