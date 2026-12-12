package memo

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"io"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
)

const (
	attachmentAccountQuota = 30 << 20
	attachmentGlobalQuota  = 2560 << 20
	attachmentLabCapacity  = 128 << 20 // Includes uncommitted and retained generations in the lab.
	attachmentFileBudget   = 25_000
)

var errAttachmentUnavailable = errors.New("attachment generation unavailable")

type attachmentLabConfig struct {
	dir             string
	users           []string
	paused          bool
	quota           int64 // Test override. Zero uses the contract default.
	enabledByConfig bool
}

type attachmentLab struct {
	root        *os.Root
	rootLock    *os.File
	users       accountScope
	paused      bool
	quota       int64
	closed      atomic.Bool
	closeOnce   sync.Once
	mu          sync.Mutex
	active      map[string]int
	total       int
	publicReads int
	files       int
	bytes       int64 // Reserved, installed, and retained bytes, not the published quota.
	capacity    int64
}

func newAttachmentLab(s *Server, cfg *attachmentLabConfig) (*attachmentLab, error) {
	if cfg == nil {
		return nil, nil
	}
	// Linux-only while using a directory fsync and hard-link publication.
	if runtime.GOOS != "linux" || (!cfg.enabledByConfig && !s.cfg.DevHTTP) || !s.store.attachmentLab || !filepath.IsAbs(cfg.dir) || len(cfg.users) == 0 {
		return nil, errors.New("attachment storage requires Linux, an absolute private directory and explicit accounts")
	}
	users, err := parseAccountScope(cfg.users)
	if err != nil {
		return nil, err
	}
	if err := os.Mkdir(cfg.dir, 0700); err != nil && !errors.Is(err, os.ErrExist) {
		return nil, errors.New("cannot create attachment lab directory")
	}
	root, rootLock, err := lockAttachmentFiles(cfg.dir)
	if err != nil {
		return nil, err
	}
	quota := cfg.quota
	if quota <= 0 || quota > attachmentAccountQuota {
		quota = attachmentAccountQuota
	}
	capacity := int64(attachmentLabCapacity)
	if cfg.enabledByConfig {
		capacity += attachmentGlobalQuota
	}
	a := &attachmentLab{root: root, rootLock: rootLock, users: users, paused: cfg.paused, quota: quota, active: make(map[string]int), capacity: capacity}
	if err = a.bind(s.store); err != nil {
		a.close()
		return nil, err
	}
	return a, nil
}

func lockAttachmentFiles(dir string) (*os.Root, *os.File, error) {
	st, err := os.Lstat(dir)
	if err != nil || !st.IsDir() || st.Mode().Perm() != 0700 {
		return nil, nil, errors.New("attachment files must be in an existing private directory, not a link")
	}
	root, err := os.OpenRoot(dir)
	if err != nil {
		return nil, nil, errors.New("cannot open attachment directory")
	}
	// Exclusive for both the HTTP listener and offline administration.
	rootLock, err := root.OpenFile(".attachment-lab.lock", os.O_CREATE|os.O_RDWR|syscall.O_NOFOLLOW|syscall.O_NONBLOCK, 0600)
	if err == nil {
		info, statErr := rootLock.Stat()
		if statErr != nil || !info.Mode().IsRegular() || info.Mode().Perm() != 0600 {
			err = errors.New("invalid attachment lock file")
		} else {
			err = syscall.Flock(int(rootLock.Fd()), syscall.LOCK_EX|syscall.LOCK_NB)
		}
	}
	if err != nil {
		if rootLock != nil {
			reportCleanupError(rootLock.Close())
		}
		reportCleanupError(root.Close())
		return nil, nil, errors.New("attachment root is locked or unsafe")
	}
	return root, rootLock, nil
}

func (a *attachmentLab) close() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.closed.Store(true)
	a.closeIfIdle()
}

// Called under mu. Shutdown must stop admission immediately without waiting
// for HTTP handlers or closing the root they still need for upload cleanup.
func (a *attachmentLab) closeIfIdle() {
	if !a.closed.Load() || a.total != 0 || a.publicReads != 0 {
		return
	}
	a.closeOnce.Do(func() {
		reportCleanupError(a.root.Close())
		reportCleanupError(a.rootLock.Close())
	})
}

// Public images have separate request limits and only share the root lifetime.
func (a *attachmentLab) beginPublicRead() bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.closed.Load() {
		return false
	}
	a.publicReads++
	return true
}

func (a *attachmentLab) endPublicRead() {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.publicReads--
	a.closeIfIdle()
}

func (a *attachmentLab) enabled(owner identity) bool {
	if a == nil || a.closed.Load() {
		return false
	}
	return a.users.permits(owner.UserID)
}

func (a *attachmentLab) syncDir() error {
	dir, err := a.root.Open(".")
	if err != nil {
		return err
	}
	return errors.Join(dir.Sync(), dir.Close())
}

func (a *attachmentLab) inspectRoot(dbID, marker string) (markerPresent bool, err error) {
	f, err := a.root.Open(".")
	if err != nil {
		return false, err
	}
	defer finishRead(f, &err)
	entries := 0
	for {
		batch, err := f.Readdir(128)
		for _, info := range batch {
			if !info.Mode().IsRegular() || info.Mode().Perm() != 0600 {
				return false, errors.New("invalid files in attachment lab directory")
			}
			name := info.Name()
			if name == gcBindingName || name == gcBindingName+".next" {
				continue
			}
			entries++
			if entries > attachmentFileBudget {
				return false, errors.New("attachment root file budget exceeded")
			}
			if name == ".attachment-lab.lock" {
				continue
			}
			if name == marker {
				markerPresent = true
				continue
			}
			prefix, id, found := strings.Cut(name, "-")
			if dbID == "" || !found || (prefix != "blob" && prefix != "stage") || !uuidPattern.MatchString(id) || info.Size() > attachmentMaxBytes {
				return false, errors.New("unbound file in attachment lab directory")
			}
			a.bytes += info.Size()
			if a.bytes > a.capacity {
				return false, errors.New("attachment lab directory exceeds physical budget")
			}
		}
		if errors.Is(err, io.EOF) {
			break
		}
		if err != nil {
			return false, err
		}
	}
	a.files = entries
	return markerPresent, nil
}

func (a *attachmentLab) bind(s *Store) error {
	const marker = ".attachment-root"
	var dbID string
	if err := s.db.QueryRow("SELECT root_id FROM attachment_storage WHERE singleton=1").Scan(&dbID); err != nil && !errors.Is(err, sql.ErrNoRows) {
		return err
	}
	markerPresent, err := a.inspectRoot(dbID, marker)
	if err != nil {
		return err
	}
	if dbID != "" && !markerPresent {
		return errors.New("attachment lab root missing its database binding")
	}
	if !markerPresent {
		m, err := a.root.OpenFile(marker, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
		if err != nil {
			return err
		}
		_, err = io.WriteString(m, uuid())
		if err == nil {
			err = m.Sync()
		}
		closeErr := m.Close()
		if err != nil || closeErr != nil || a.syncDir() != nil {
			return errors.New("cannot persist attachment lab binding")
		}
		a.files++
	}
	m, err := a.root.Open(marker)
	if err != nil {
		return err
	}
	raw, err := io.ReadAll(io.LimitReader(m, 37))
	err = errors.Join(err, m.Close())
	if err != nil || !uuidPattern.Match(raw) || (dbID != "" && dbID != string(raw)) {
		return errors.New("attachment lab directory belongs to another database")
	}
	if dbID == "" {
		_, err = s.db.Exec("INSERT INTO attachment_storage(singleton,root_id) VALUES(1,?)", string(raw))
	}
	return err
}

func (a *attachmentLab) slot(user string) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.closed.Load() || a.total == 8 || a.active[user] == 2 {
		return false
	}
	a.total++
	a.active[user]++
	return true
}

func (a *attachmentLab) releaseSlot(user string) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.total--
	a.active[user]--
	if a.active[user] == 0 {
		delete(a.active, user)
	}
	a.closeIfIdle()
}

func (a *attachmentLab) reserve(n int64) bool {
	a.mu.Lock()
	defer a.mu.Unlock()
	if n > a.capacity-a.bytes || a.files+2 > attachmentFileBudget {
		return false
	}
	var free syscall.Statfs_t
	if err := syscall.Fstatfs(int(a.rootLock.Fd()), &free); err != nil ||
		free.Bsize <= 0 || uint64((64<<20)+n)/uint64(free.Bsize)+1 > uint64(free.Bavail) {
		return false
	}
	a.bytes += n
	a.files += 2 // reserve both the stage and hard-link names
	return true
}

func (a *attachmentLab) release(n int64, files int) {
	a.mu.Lock()
	defer a.mu.Unlock()
	a.bytes -= n
	a.files -= files
}

type attachmentObject struct {
	Digest string `json:"digest"`
	MIME   string `json:"mime"`
	Size   int64  `json:"size"`
	Width  uint32 `json:"width"`
	Height uint32 `json:"height"`
	gen    string
	bad    bool
}

func attachmentMetadata(ctx context.Context, q querier, user, digest string) (m attachmentObject, err error) {
	m.Digest = digest
	err = q.QueryRowContext(ctx, "SELECT generation,mime,size,width,height,invalid FROM attachment_objects WHERE user_id=? AND digest=?", user, digest).
		Scan(&m.gen, &m.MIME, &m.Size, &m.Width, &m.Height, &m.bad)
	return
}

func (a *attachmentLab) open(m attachmentObject) (*os.File, error) {
	if m.bad || !uuidPattern.MatchString(m.gen) {
		return nil, errAttachmentUnavailable
	}
	name := "blob-" + m.gen
	before, err := a.root.Lstat(name)
	if errors.Is(err, os.ErrNotExist) {
		return nil, errAttachmentUnavailable
	}
	if err != nil {
		return nil, err
	}
	if !before.Mode().IsRegular() || before.Mode().Perm() != 0600 || before.Size() != m.Size {
		return nil, errAttachmentUnavailable
	}
	f, err := a.root.Open(name)
	if errors.Is(err, os.ErrNotExist) {
		return nil, errAttachmentUnavailable
	}
	if err != nil {
		return nil, err
	}
	after, err := f.Stat()
	if err != nil || !os.SameFile(before, after) || after.Size() != m.Size {
		reportCleanupError(f.Close())
		if err != nil {
			return nil, err
		}
		return nil, errAttachmentUnavailable
	}
	return f, nil
}

func (a *attachmentLab) check(m attachmentObject) ([]byte, error) {
	f, err := a.open(m)
	if err != nil {
		return nil, err
	}
	raw, err := io.ReadAll(io.LimitReader(f, m.Size+1))
	finishRead(f, &err)
	if err != nil {
		return nil, err
	}
	digest := sha256.Sum256(raw)
	if int64(len(raw)) != m.Size || hex.EncodeToString(digest[:]) != m.Digest {
		return nil, errAttachmentUnavailable
	}
	return raw, nil
}
