package memo

import (
	"context"
	"crypto/subtle"
	"database/sql"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"runtime"
	"slices"
	"strings"
	"sync"
	"syscall"
	"time"
)

type trafficWriter struct {
	http.ResponseWriter
	status int
	reason string
}

func (w *trafficWriter) WriteHeader(status int) {
	w.status = status
	w.ResponseWriter.WriteHeader(status)
}
func (w *trafficWriter) Unwrap() http.ResponseWriter { return w.ResponseWriter }
func (w *trafficWriter) Flush()                      { _ = http.NewResponseController(w.ResponseWriter).Flush() }

type trafficCount struct {
	Requests int64 `json:"requests"`
	Rejected int64 `json:"rejected"`
	Errors   int64 `json:"errors"`
	Micros   int64 `json:"micros"`
}

// Only fixed route groups and known server codes enter the in-memory history.
// Never retain the request path, response body, account, or request ID.
type requestFailure struct {
	Group  string `json:"group"`
	Status int    `json:"status"`
	Reason string `json:"reason"`
	Count  int64  `json:"count"`
	Last   string `json:"last"`
}

type minuteCount struct {
	Minute int64 `json:"minute"`
	trafficCount
	Failures []requestFailure `json:"failures,omitempty"`
}

func (b *minuteCount) recordFailure(w *trafficWriter, group string, now time.Time) {
	reason := "unavailable"
	switch w.reason {
	case "SERVER_BUSY", "ATTACHMENTS_DISABLED", "ATTACHMENT_GC_DISABLED", "ATTACHMENT_STORAGE_FULL", "ATTACHMENT_INDEX_INCOMPLETE", "INTERNAL_ERROR":
		reason = w.reason
	}
	for i := range b.Failures {
		f := &b.Failures[i]
		if f.Group == group && f.Status == w.status && f.Reason == reason {
			f.Count++
			f.Last = stamp(now)
			return
		}
	}
	b.Failures = append(b.Failures, requestFailure{Group: group, Status: w.status, Reason: reason, Count: 1, Last: stamp(now)})
}

type serviceTraffic struct {
	mu      sync.Mutex
	started time.Time
	totals  map[string]trafficCount
	history [60]minuteCount
}

func newTraffic() *serviceTraffic {
	return &serviceTraffic{started: time.Now(), totals: map[string]trafficCount{"push": {}, "pull": {}, "images": {}, "sharing": {}, "web": {}, "other": {}}}
}

func routeGroup(path string) string {
	route := strings.TrimPrefix(path, webPrefix)
	switch {
	case route == "/v1/sync/push":
		return "push"
	case route == "/v1/sync/pull":
		return "pull"
	case strings.HasPrefix(route, "/v1/attachments/"):
		return "images"
	case shareAPIRoute(route) || strings.HasPrefix(path, "/s/"):
		return "sharing"
	case strings.HasPrefix(path, webPrefix+"/"):
		return "web"
	case path == "/healthz" || strings.HasPrefix(path, "/app/"):
		return ""
	default:
		return "other"
	}
}

func (c *trafficCount) add(status int, us int64) {
	c.Requests++
	if status >= 500 {
		c.Errors++
	} else if status >= 400 {
		c.Rejected++
	}
	c.Micros += us
}

func (t *serviceTraffic) finish(w *trafficWriter, group string, start time.Time) {
	if group == "" || w.Header().Get("Content-Type") == "text/event-stream" {
		return
	}
	now := time.Now()
	minute := now.Unix() / 60
	us := now.Sub(start).Microseconds()
	t.mu.Lock()
	defer t.mu.Unlock()
	c := t.totals[group]
	c.add(w.status, us)
	t.totals[group] = c
	b := &t.history[minute%60]
	if b.Minute != minute {
		*b = minuteCount{Minute: minute}
	}
	b.add(w.status, us)
	if w.status >= http.StatusInternalServerError {
		b.recordFailure(w, group, now)
	}
}

func (t *serviceTraffic) snapshot() (map[string]trafficCount, []minuteCount) {
	t.mu.Lock()
	defer t.mu.Unlock()
	groups := make(map[string]trafficCount)
	for k, v := range t.totals {
		groups[k] = v
	}
	now := time.Now().Unix() / 60
	minutes := []minuteCount{}
	for i := max(t.started.Unix()/60, now-59); i <= now; i++ {
		b := t.history[i%60]
		if b.Minute != i {
			b = minuteCount{Minute: i}
		}
		// The HTTP response is encoded after the mutex is released.
		b.Failures = slices.Clone(b.Failures)
		minutes = append(minutes, b)
	}
	return groups, minutes
}

func (s *Server) streamsCount() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.streams)
}

// Only an explicitly provisioned, authenticated loopback collector may scrape.
// Browser headers, forwarded requests and application credentials are rejected.
func (s *Server) scrape(w http.ResponseWriter, r *http.Request) {
	host, _, _ := net.SplitHostPort(r.RemoteAddr)
	if r.Method != http.MethodGet || s.admin.metricsHash == "" || !net.ParseIP(host).IsLoopback() ||
		r.Header.Get("Origin") != "" || r.Header.Get("X-Forwarded-For") != "" || r.Header.Get("X-Forwarded-Proto") != "" ||
		subtle.ConstantTimeCompare([]byte(s.admin.metricsHash), []byte(hash(r.Header.Get("Authorization")))) != 1 {
		http.NotFound(w, r)
		return
	}
	groups, _ := s.traffic.snapshot()
	w.Header().Set("Content-Type", "text/plain; version=0.0.4; charset=utf-8")
	_, _ = fmt.Fprintf(w, "memo_sse_connections %d\n", s.streamsCount())
	for _, name := range []string{"push", "pull", "images", "sharing", "web", "other"} {
		g := groups[name]
		_, _ = fmt.Fprintf(w, "memo_requests_total{group=%q} %d\nmemo_errors_total{group=%q} %d\nmemo_rejected_total{group=%q} %d\nmemo_request_seconds_total{group=%q} %.6f\n", name, g.Requests, name, g.Errors, name, g.Rejected, name, float64(g.Micros)/1e6)
	}
}

func (s *Server) adminOverview(ctx context.Context, tx *sql.Tx, name, email string) (adminData, error) {
	now := stamp(s.store.now())
	rows, err := adminRows(ctx, tx, `SELECT
 (SELECT count(*) FROM users) AS users,
 (SELECT count(*) FROM account_limits WHERE suspended=1) AS suspended,
 (SELECT count(*) FROM invitations WHERE revoked_at IS NULL AND used_at IS NULL AND expires_at>?) AS invites,
 (SELECT count(*) FROM devices WHERE revoked_at IS NULL AND expires_at>?) AS devices,
 (SELECT count(*) FROM note_share_states WHERE epoch=? AND token IS NOT NULL AND expires_at>?) AS shares,
 (SELECT COALESCE(sum(size),0) FROM attachment_objects WHERE invalid=0) AS bytes,
 (SELECT count(*) FROM attachment_objects WHERE invalid<>0) AS invalid,
 (SELECT user_version FROM pragma_user_version) AS schema,
 (SELECT page_count FROM pragma_page_count)*(SELECT page_size FROM pragma_page_size) AS dbBytes`, now, now, s.cfg.Epoch, now)
	if err != nil {
		return nil, err
	}
	tasks, err := adminRows(ctx, tx, "SELECT job,status,reported_at AS time,last_success AS success FROM admin_reports WHERE epoch=? ORDER BY job", s.cfg.Epoch)
	if err != nil {
		return nil, err
	}
	recent, err := adminRows(ctx, tx, "SELECT occurred_at AS time,actor,action FROM admin_audit ORDER BY id DESC LIMIT 5")
	if err != nil {
		return nil, err
	}
	groups, history := s.traffic.snapshot()
	var mem runtime.MemStats
	runtime.ReadMemStats(&mem)
	path, err := url.Parse(s.store.readDSN)
	if err != nil {
		return nil, err
	}
	host := adminData{"platform": runtime.GOOS + " / " + runtime.GOARCH, "cpus": runtime.NumCPU(), "memory": mem.Alloc, "runtime": runtime.Version()}
	var fs syscall.Statfs_t
	if syscall.Statfs(path.Path, &fs) == nil {
		host["free"] = uint64(fs.Bsize) * uint64(fs.Bavail)
	}
	cfg := s.cfg
	flags := adminData{
		"web": s.webOrigin != nil, "images": s.attachments != nil, "upload": s.attachments != nil && !s.attachments.paused,
		"share": s.shares != nil, "shareImages": !cfg.ShareTextOnly && s.shares != nil && s.attachments != nil,
		"bootstrap": s.bootstrap != nil, "registration": !cfg.RegistrationDisabled,
		"login": cfg.LoginFailures, "register": cfg.RegisterAttempts, "metrics": s.admin.metricsHash != "",
		"imageScope": scopeLabel(cfg.AttachmentsUsers), "shareScope": scopeLabel(cfg.ShareUsers), "bootstrapScope": scopeLabel(cfg.BootstrapUsers),
	}
	d := adminData{"now": now, "version": cfg.Build, "username": name, "email": email, "policy": s.policy.Load(), "flags": flags,
		"stats": rows[0], "jobs": tasks, "recent": recent, "groups": groups, "history": history, "started": stamp(s.traffic.started),
		"streams": s.streamsCount(), "host": host, "capacity": attachmentGlobalQuota}
	return d, s.enrich(ctx, tx, d)
}

func scopeLabel(scope []string) int {
	if len(scope) == 1 && scope[0] == "all" {
		return 0
	}
	return len(scope)
}

func (s *Server) adminDiagnose(ctx context.Context) (adminData, error) {
	db, err := sql.Open("sqlite", s.store.readDSN)
	if err != nil {
		return nil, err
	}
	defer func() { _ = db.Close() }()
	var result string
	if err = db.QueryRowContext(ctx, "PRAGMA quick_check(1)").Scan(&result); err != nil {
		return nil, err
	}
	return adminData{"ok": result == "ok", "time": stamp(s.store.now())}, nil
}
