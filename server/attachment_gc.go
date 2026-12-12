package memo

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"html"
	"os"
	"path/filepath"
	"regexp"
	"runtime"
	"strings"
	"time"
)

const gcGrace = 7 * 24 * time.Hour
const gcBatch = 256

var gcHex = regexp.MustCompile(`[0-9a-f]{64}`)

// In addition to the Markdown index, err on the side of keeping a digest mentioned
// literally or using character references (including non-rendering text).
func gcMentions(body string) ([]string, bool) {
	if strings.Contains(body, "&") {
		body = html.UnescapeString(body)
	}
	hits := gcHex.FindAllString(body, 2049)
	return hits, len(hits) <= 2048
}
func invalidateGCObservations(ctx context.Context, tx *sql.Tx, user, body string, complete bool) error {
	var watching bool
	if err := tx.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM attachment_gc_observations WHERE user_id=?)", user).Scan(&watching); err != nil || !watching {
		return err
	}
	hits, ok := gcMentions(body)
	if !complete || !ok {
		_, err := tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations WHERE user_id=?", user)
		return err
	}
	if len(hits) == 0 {
		return nil
	}
	raw, err := json.Marshal(hits)
	if err != nil {
		return err
	}
	_, err = tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations WHERE user_id=? AND digest IN (SELECT value FROM json_each(?))", user, string(raw))
	return err
}

type gcKey struct{ user, digest string }
type gcObject struct {
	gcKey
	gen   string
	size  int64
	since sql.NullInt64
}

// CollectAttachmentsOffline runs a bounded scheduled check on an already migrated
// and bound Linux instance. Both the listener and other maintenance writers must
// be stopped. The paired archive must be verified before publication is retired.
// Returns counts only; it never exposes object names, notes, or accounts.
func CollectAttachmentsOffline(ctx context.Context, database, epochFile, blobs, archive string) (marked, retired int, err error) {
	if runtime.GOOS != "linux" {
		return 0, 0, errors.New("offline GC requires Linux")
	}
	for _, p := range []string{database, epochFile, blobs, archive} {
		real, e := filepath.EvalSymlinks(p)
		if !filepath.IsAbs(p) || e != nil || real != filepath.Clean(p) {
			return 0, 0, errors.New("GC requires existing absolute non-link paths")
		}
	}
	for _, p := range []string{database, epochFile, blobs} {
		if p == archive || strings.HasPrefix(p, archive+"/") || strings.HasPrefix(archive, p+"/") {
			return 0, 0, errors.New("archive must be separate from live data")
		}
	}
	for _, p := range []string{database, epochFile, epochFile + ".lock", filepath.Join(blobs, ".attachment-lab.lock")} {
		st, e := os.Lstat(p)
		if e != nil || !st.Mode().IsRegular() || st.Mode().Perm() != 0600 {
			return 0, 0, errors.New("GC requires an initialized private instance")
		}
	}
	lock, err := LockEpoch(epochFile)
	if err != nil {
		return 0, 0, err
	}
	defer func() { reportCleanupError(lock.Close()) }()
	epoch, err := LoadEpoch(epochFile, true)
	if err != nil {
		return 0, 0, err
	}
	root, fl, err := lockAttachmentFiles(blobs)
	if err != nil {
		return 0, 0, err
	}
	a := &attachmentLab{root: root, rootLock: fl}
	defer a.close()
	if err = verifyGCInstance(a, database, epochFile, epoch); err != nil {
		return 0, 0, err
	}
	s, err := OpenForMaintenance(database)
	if err != nil {
		return 0, 0, err
	}
	// The retirement may already be committed when the maintenance handles close.
	defer func() { reportCleanupError(s.Close()) }()
	return s.collectOffline(ctx, a, epoch, archive, s.now())
}

func (s *Store) collectOffline(ctx context.Context, a *attachmentLab, epoch, archive string, now time.Time) (int, int, error) {
	var rootID string
	if err := s.db.QueryRowContext(ctx, "SELECT root_id FROM attachment_storage WHERE singleton=1").Scan(&rootID); err != nil {
		return 0, 0, err
	}
	if err := verifyRootID(a.root, rootID); err != nil {
		return 0, 0, err
	}
	var last int64
	var prev string
	err := s.db.QueryRowContext(ctx, "SELECT epoch,last_ms FROM attachment_gc_clock WHERE singleton=1").Scan(&prev, &last)
	if err != nil && !errors.Is(err, sql.ErrNoRows) {
		return 0, 0, err
	}
	due := prev != epoch || now.UnixMilli()-last >= gcGrace.Milliseconds()
	if !due {
		var pending bool
		if err = s.db.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM attachment_gc_intents)").Scan(&pending); err != nil || !pending {
			return 0, 0, err
		}
	}
	verified, err := inspectAttachmentArchive(ctx, archive)
	if err != nil {
		return 0, 0, err
	}
	if verified.RootID != rootID {
		return 0, 0, errors.New("GC archive root mismatch")
	}
	if !due {
		return 0, 0, s.finishGCIntents(ctx, a)
	}
	backed := make(map[string]archivedAttachment, len(verified.Objects))
	for _, o := range verified.Objects {
		backed[o.Generation] = o
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return 0, 0, err
	}
	defer rollbackIfOpen(tx)
	if prev != epoch {
		if _, err = tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations"); err != nil {
			return 0, 0, err
		}
	}
	// A missing or outdated revision (including a trashed note) is not proof of absence.
	blocked := map[string]bool{}
	rows, err := tx.QueryContext(ctx, `SELECT o.user_id,o.digest,o.generation,o.size,m.since_ms FROM attachment_objects o LEFT JOIN attachment_gc_observations m ON m.user_id=o.user_id AND m.digest=o.digest AND m.generation=o.generation WHERE o.invalid=0 AND NOT EXISTS (SELECT 1 FROM attachment_note_refs r WHERE r.user_id=o.user_id AND r.digest=o.digest) ORDER BY o.user_id,o.digest`)
	if err != nil {
		return 0, 0, err
	}
	var objects []gcObject
	for rows.Next() {
		var o gcObject
		if err = rows.Scan(&o.user, &o.digest, &o.gen, &o.size, &o.since); err != nil {
			break
		}
		objects = append(objects, o)
		if len(objects) > attachmentFileBudget {
			err = errors.New("GC object budget exceeded")
			break
		}
	}
	if err == nil {
		err = rows.Err()
	}
	finishRead(rows, &err)
	if err != nil {
		return 0, 0, err
	}
	// Independent protection for possible parser disagreement. Keep memory bounded
	// by the object set and stop rather than accept partial evidence.
	possible := make(map[gcKey]bool, len(objects))
	for _, o := range objects {
		possible[o.gcKey] = true
	}
	if len(objects) > 0 {
		rows, err = tx.QueryContext(ctx, `SELECT n.user_id,n.content,coalesce(i.revision=n.rev AND i.complete=1,0) FROM notes n LEFT JOIN attachment_note_index i ON i.user_id=n.user_id AND i.note_id=n.id WHERE n.purged=0`)
		if err != nil {
			return 0, 0, err
		}
		for rows.Next() {
			var user, body string
			var trusted bool
			if err = rows.Scan(&user, &body, &trusted); err != nil {
				break
			}
			if !trusted || blocked[user] {
				blocked[user] = true
				continue
			}
			hits, ok := gcMentions(body)
			if !ok {
				blocked[user] = true
				continue
			}
			for _, d := range hits {
				delete(possible, gcKey{user, d})
			}
		}
		if err == nil {
			err = rows.Err()
		}
		finishRead(rows, &err)
		if err != nil {
			return 0, 0, err
		}
	}
	for user := range blocked {
		if _, err = tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations WHERE user_id=?", user); err != nil {
			return 0, 0, err
		}
	}
	marked, retired := 0, 0
	for _, o := range objects {
		if blocked[o.user] {
			continue
		}
		if !possible[o.gcKey] {
			if o.since.Valid {
				_, err = tx.ExecContext(ctx, "DELETE FROM attachment_gc_observations WHERE user_id=? AND digest=?", o.user, o.digest)
			}
			if err != nil {
				return 0, 0, err
			}
			continue
		}
		v, ok := backed[o.gen]
		if !ok || v.Digest != o.digest || v.Size != o.size {
			return 0, 0, errors.New("GC requires a matching paired archive")
		}
		if !o.since.Valid {
			if marked >= gcBatch {
				continue
			}
			_, err = tx.ExecContext(ctx, "INSERT INTO attachment_gc_observations(user_id,digest,generation,since_ms) VALUES(?,?,?,?)", o.user, o.digest, o.gen, now.UnixMilli())
			marked++
		} else if retired < gcBatch && o.since.Int64 <= now.Add(-gcGrace).UnixMilli() {
			if _, err = tx.ExecContext(ctx, "INSERT INTO attachment_gc_intents(generation) VALUES(?)", o.gen); err == nil {
				var res sql.Result
				res, err = tx.ExecContext(ctx, "DELETE FROM attachment_objects WHERE user_id=? AND digest=? AND generation=?", o.user, o.digest, o.gen)
				if err == nil {
					n, e := res.RowsAffected()
					if e != nil || n != 1 {
						return 0, 0, errors.New("GC generation changed")
					}
				}
			}
			retired++
		}
		if err != nil {
			return 0, 0, err
		}
	}
	if _, err = tx.ExecContext(ctx, "INSERT OR REPLACE INTO attachment_gc_clock(singleton,epoch,last_ms) VALUES(1,?,?)", epoch, now.UnixMilli()); err != nil {
		return 0, 0, err
	}
	if err = tx.Commit(); err != nil {
		return 0, 0, err
	}
	return marked, retired, s.finishGCIntents(ctx, a)
}
func (s *Store) finishGCIntents(ctx context.Context, a *attachmentLab) error {
	for i := 0; i < gcBatch; i++ {
		var gen string
		err := s.db.QueryRowContext(ctx, "SELECT generation FROM attachment_gc_intents ORDER BY generation LIMIT 1").Scan(&gen)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		var live bool
		if err = s.db.QueryRowContext(ctx, "SELECT EXISTS(SELECT 1 FROM attachment_objects WHERE generation=?)", gen).Scan(&live); err != nil {
			return err
		}
		if live || !uuidPattern.MatchString(gen) {
			return errors.New("invalid GC intent")
		}
		name := "blob-" + gen
		st, err := a.root.Lstat(name)
		if err == nil {
			if !st.Mode().IsRegular() || st.Mode().Perm() != 0600 {
				return errors.New("unsafe GC target")
			}
			err = a.root.Remove(name)
		}
		if err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
		if err = a.syncDir(); err != nil {
			return err
		}
		if _, err = s.db.ExecContext(ctx, "DELETE FROM attachment_gc_intents WHERE generation=?", gen); err != nil {
			return err
		}
	}
	return nil
}
