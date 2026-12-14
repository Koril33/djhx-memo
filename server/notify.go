package memo

import (
	"context"
	"crypto/rand"
	"crypto/subtle"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"math/big"
	"net"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"time"
)

type channelInput struct {
	Backup     bool     `json:"backup"`
	Offsite    bool     `json:"offsite"`
	Mail       bool     `json:"mail"`
	Hook       bool     `json:"hook"`
	Host       string   `json:"host"`
	Port       int      `json:"port"`
	TLS        string   `json:"tls"`
	User       string   `json:"user"`
	Secret     string   `json:"secret"`
	From       string   `json:"from"`
	Recipient  string   `json:"recipient"`
	Endpoint   string   `json:"endpoint"`
	HookEvents []string `json:"hookEvents"`
	Events     []string `json:"events"`
	EraseMail  bool     `json:"eraseMail"`
	EraseHook  bool     `json:"eraseHook"`
}

type notifyConfig struct {
	channelInput
	Epoch                     string
	Verified                  bool
	BackupSince, OffsiteSince time.Time
	Proof, Nonce              string
	Deadline                  time.Time
}

func loadNotify(ctx context.Context, q querier, epoch string) (notifyConfig, string, error) {
	n := notifyConfig{channelInput: channelInput{Port: 587, TLS: "starttls", HookEvents: []string{"storage", "service", "jobs", "security"}, Events: []string{"storage", "service", "jobs", "security"}}}
	rev, err := readPreference(ctx, q, "notify", &n)
	if n.Epoch != epoch {
		n.Mail, n.Hook, n.Verified = false, false, false
		n.Proof, n.Nonce, n.Endpoint = "", "", ""
	}
	return n, strconv.FormatInt(rev, 10), err
}

func (n notifyConfig) view(version string, now time.Time, epoch string) adminData {
	in := n.channelInput
	in.Secret, in.Endpoint = "", ""
	return adminData{"form": in, "version": version, "verified": n.Verified, "pending": n.Proof != "" && now.Before(n.Deadline), "hasSecret": n.Secret != "", "hasHook": n.Endpoint != "", "reset": n.Epoch != "" && n.Epoch != epoch}
}

func (n channelInput) valid() bool {
	if len(n.Host) > 253 || len(n.Secret) > 512 || len(n.User) > 254 || len(n.Endpoint) > 2048 || len(n.HookEvents) > 6 || len(n.Events) > 6 || (n.TLS != "starttls" && n.TLS != "tls") || n.Port < 1 || n.Port > 65535 {
		return false
	}
	for _, e := range slices.Concat(n.Events, n.HookEvents) {
		if !slices.Contains([]string{"storage", "service", "jobs", "security", "registration", "warning"}, e) {
			return false
		}
	}
	if n.Mail || n.Host != "" || n.From != "" || n.User != "" || n.Secret != "" {
		if !validAdminEmail(n.Recipient) || !validAdminEmail(n.From) || n.Host == "" || strings.ContainsAny(n.Host, " /@?#:\\") || strings.ContainsAny(n.User+n.Host, "\x00\r\n") || (n.User == "") != (n.Secret == "") {
			return false
		}
		if ip := net.ParseIP(n.Host); ip != nil && !publicIP(ip) {
			return false
		}
	}
	if n.Hook || n.Endpoint != "" {
		u, err := url.Parse(n.Endpoint)
		if err != nil || u.Scheme != "https" || u.User != nil || u.Hostname() == "" || u.Fragment != "" {
			return false
		}
		if ip := net.ParseIP(u.Hostname()); ip != nil && !publicIP(ip) {
			return false
		}
	}
	return true
}

func (s *Server) saveChannels(ctx context.Context, tx *sql.Tx, in adminInput) error {
	if in.Notify == nil {
		return errInput
	}
	n, v, err := loadNotify(ctx, tx, s.cfg.Epoch)
	if err != nil {
		return err
	}
	if v != in.Version {
		return errConflict
	}
	x := *in.Notify
	if x.EraseMail {
		x.Host, x.User, x.Secret, x.From, x.Recipient = "", "", "", "", ""
		x.Mail = false
	} else if x.Secret == "" {
		// Never send a saved credential to a different relay.
		if n.Secret != "" && (x.Host != n.Host || x.Port != n.Port || x.User != n.User || x.TLS != n.TLS) {
			return errInput
		}
		x.Secret = n.Secret
	}
	if x.EraseHook {
		x.Hook = false
		x.Endpoint = ""
	} else if x.Endpoint == "" {
		x.Endpoint = n.Endpoint
	}
	x.EraseMail, x.EraseHook = false, false
	if !x.valid() {
		return errInput
	}
	now := s.store.now()
	if !n.Backup && x.Backup {
		n.BackupSince = now
	}
	if !n.Offsite && x.Offsite {
		n.OffsiteSince = now
	}
	if x.Recipient != n.Recipient || x.Host != n.Host || x.Port != n.Port || x.User != n.User || x.Secret != n.Secret || x.TLS != n.TLS || x.From != n.From {
		n.Verified = false
		n.Proof = ""
		n.Nonce = ""
	}
	if n.Recipient != x.Recipient || n.Mail != x.Mail || n.Endpoint != x.Endpoint || n.Hook != x.Hook {
		var ds dispatchState
		rev, e := readPreference(ctx, tx, "delivery", &ds)
		if e != nil {
			return e
		}
		if n.Recipient != x.Recipient || n.Mail != x.Mail {
			ds.Mail = delivery{}
		}
		if n.Endpoint != x.Endpoint || n.Hook != x.Hook {
			ds.Hook = delivery{}
		}
		if e = savePreference(ctx, tx, "delivery", strconv.FormatInt(rev, 10), ds); e != nil {
			return e
		}
	}
	n.channelInput = x
	n.Epoch = s.cfg.Epoch
	return savePreference(ctx, tx, "notify", v, n)
}

var errDelivery = errors.New("delivery failed")

// Channel tests require the current saved revision. Network waits must never
// hold the single SQLite writer. Verification codes are short-lived and salted.
func (s *Server) checkChannel(ctx context.Context, tx *sql.Tx, cmd string, in adminInput) (adminData, error) {
	n, v, err := loadNotify(ctx, tx, s.cfg.Epoch)
	if err != nil {
		return nil, err
	}
	if v != in.Version || n.Epoch != s.cfg.Epoch {
		return nil, errConflict
	}
	if blocked, _ := s.limited("notify:"+cmd, 5, 10*time.Minute, true); blocked {
		return nil, errLimit
	}
	now := s.store.now()
	if cmd == "verifyMail" {
		if n.Proof == "" || !now.Before(n.Deadline) || subtle.ConstantTimeCompare([]byte(hash(n.Nonce+in.Code)), []byte(n.Proof)) != 1 {
			return nil, errInput
		}
		n.Proof, n.Nonce, n.Verified = "", "", true
	} else if cmd == "mailTest" && n.Host == "" || cmd == "hookTest" && n.Endpoint == "" {
		return nil, errInput
	}
	code := ""
	if cmd == "mailTest" {
		val, e := rand.Int(rand.Reader, big.NewInt(1000000))
		if e != nil {
			return nil, e
		}
		code = fmt.Sprintf("%06d", val)
		n.Nonce = randomToken()
		n.Proof = hash(n.Nonce + code)
		n.Deadline = now.Add(10 * time.Minute)
	}
	if cmd == "verifyMail" {
		if err = savePreference(ctx, tx, "notify", v, n); err != nil {
			return nil, err
		}
	}
	if err = audit(ctx, tx, stamp(now), "admin", cmd, ""); err != nil {
		return nil, err
	}
	if err = tx.Commit(); err != nil {
		return nil, err
	}
	if cmd != "verifyMail" {
		if err = s.sendNotice(ctx, n, cmd == "mailTest", notice{Event: "test", State: "test", Time: stamp(now)}, code); err != nil {
			return nil, errDelivery
		}
	}
	if cmd == "mailTest" {
		after, e := s.store.db.BeginTx(ctx, nil)
		if e != nil {
			return nil, e
		}
		defer rollbackIfOpen(after)
		if e = savePreference(ctx, after, "notify", v, n); e != nil {
			return nil, e
		}
		return adminData{}, after.Commit()
	}
	return adminData{}, nil
}

type notice struct {
	Event string `json:"event"`
	State string `json:"state"`
	Time  string `json:"time"`
}

type delivery struct {
	Active map[string]string `json:"active"`
	Failed bool              `json:"failed"`
	Last   string            `json:"last"`
}
type dispatchState struct {
	Epoch string
	Mail  delivery
	Hook  delivery
}

func incidentGroup(k string) string {
	switch k {
	case "capacity", "disk", "invalid":
		return "storage"
	case "server":
		return "service"
	case "password", "login":
		return "security"
	case "registered":
		return "registration"
	case "warning", "recentErrors":
		return "warning"
	}
	return "jobs"
}

// Store stable event identifiers only. Never include a request, account name,
// path, note, link, IP, mail address or upstream error in a payload.
func (s *Server) incidents(ctx context.Context, tx *sql.Tx, d adminData, n notifyConfig) (map[string]string, error) {
	active := map[string]string{}
	now := s.store.now()
	stats := d["stats"].(adminData)
	bytes := stats["bytes"].(int64)
	p := s.policy.Load()
	if stats["invalid"].(int64) > 0 {
		active["invalid"] = "active"
	}
	if bytes >= attachmentGlobalQuota*95/100 {
		active["capacity"] = "active"
	} else if bytes >= attachmentGlobalQuota*int64(p.Warning)/100 {
		active["warning"] = "active"
	}
	if free, ok := d["host"].(adminData)["free"].(uint64); ok && free < 256<<20 {
		active["disk"] = "active"
	}
	hist := d["history"].([]minuteCount)
	bad := 0
	for _, b := range hist[max(0, len(hist)-5):] {
		if b.Errors > 0 {
			bad++
		}
	}
	if bad >= 2 {
		active["server"] = "active"
	} else if bad > 0 {
		active["recentErrors"] = "active"
	}
	for _, key := range []string{"backup", "offsite", "gc", "restore"} {
		enabled := key == "backup" && n.Backup || key == "offsite" && n.Offsite
		since := n.BackupSince
		if key == "offsite" {
			since = n.OffsiteSince
		}
		for _, r := range d["jobs"].([]adminData) {
			if r["job"] != key {
				continue
			}
			at, _ := time.Parse(time.RFC3339, r["time"].(string))
			if r["status"] == "failed" {
				active[key] = "failed"
			}
			if at.After(since) {
				since = at
			}
		}
		if enabled && active[key] == "" && now.Sub(since) > time.Duration(p.BackupHours)*time.Hour {
			active[key] = "overdue"
		}
	}
	var pass, user sql.NullString
	if err := tx.QueryRowContext(ctx, "SELECT (SELECT max(occurred_at) FROM admin_audit WHERE action IN ('reset','password')), (SELECT max(created_at) FROM users)").Scan(&pass, &user); err != nil {
		return nil, err
	}
	if pass.String > stamp(now.Add(-time.Hour)) {
		active["password"] = pass.String
	}
	if user.String > stamp(now.Add(-time.Hour)) {
		active["registered"] = user.String
	}
	s.mu.Lock()
	for k, r := range s.rates {
		if strings.HasPrefix(k, "admin-auth:") && r.count >= 10 && now.Before(r.expires) {
			active["login"] = "active"
			break
		}
	}
	s.mu.Unlock()
	return active, nil
}

func (s *Server) enrich(ctx context.Context, tx *sql.Tx, d adminData) error {
	cfg := siteDefaults()
	rev, err := readPreference(ctx, tx, "site", &cfg)
	if err != nil {
		return err
	}
	d["site"] = cfg
	d["siteVersion"] = strconv.FormatInt(rev, 10)
	d["cleanup"], err = inviteFilters(ctx, tx, s.store.now())
	if err != nil {
		return err
	}
	n, v, err := loadNotify(ctx, tx, s.cfg.Epoch)
	if err != nil {
		return err
	}
	d["notify"] = n.view(v, s.store.now(), s.cfg.Epoch)
	var ds dispatchState
	if _, err = readPreference(ctx, tx, "delivery", &ds); err != nil {
		return err
	}
	if ds.Epoch != s.cfg.Epoch {
		ds = dispatchState{}
	}
	d["delivery"] = adminData{"mail": ds.Mail, "hook": ds.Hook}
	d["incidents"], err = s.incidents(ctx, tx, d, n)
	return err
}

func (s *Server) deliver(ctx context.Context, n notifyConfig, mail bool, prev delivery, active map[string]string, version string) delivery {
	if prev.Active == nil {
		prev.Active = map[string]string{}
	}
	if prev.Failed && prev.Last > stamp(s.store.now().Add(-5*time.Minute)) {
		return prev
	}
	events := n.Events
	if !mail {
		events = n.HookEvents
	}
	next := map[string]string{}
	for k, v := range active {
		group := incidentGroup(k)
		switch k {
		case "warning":
			k, v = "capacity", "warning"
		case "recentErrors":
			k, v = "server", "warning"
		}
		if slices.Contains(events, group) || (k == "capacity" || k == "server") && slices.Contains(events, "warning") {
			next[k] = v
		} else if v == "warning" && prev.Active[k] != "" {
			// The fault is below the subscribed severity, but has not cleared yet.
			next[k] = prev.Active[k]
		}
	}
	send := func(k, state string) bool {
		call, cancel := context.WithTimeout(ctx, 7*time.Second)
		defer cancel()
		var current string
		if err := s.store.db.QueryRowContext(call, "SELECT CAST(revision AS TEXT) FROM instance_preferences WHERE key='notify'").Scan(&current); err != nil || current != version {
			return false
		}
		prev.Last = stamp(s.store.now())
		if s.sendNotice(call, n, mail, notice{k, state, prev.Last}, "") != nil {
			prev.Failed = true
			return false
		}
		prev.Failed = false
		return true
	}
	for k, v := range next {
		if prev.Active[k] != v {
			state := v
			if k == "password" || k == "registered" {
				state = "occurred"
			}
			if !send(k, state) {
				return prev
			}
			prev.Active[k] = v
		}
	}
	for k := range prev.Active {
		if _, ok := next[k]; ok {
			continue
		}
		// Disabling a deadline is not evidence of a successful backup.
		if prev.Active[k] == "overdue" && (k == "backup" && !n.Backup || k == "offsite" && !n.Offsite) {
			delete(prev.Active, k)
			continue
		}
		if (slices.Contains(events, incidentGroup(k)) || (k == "capacity" || k == "server") && slices.Contains(events, "warning")) && k != "password" && k != "registered" && !send(k, "resolved") {
			return prev
		}
		delete(prev.Active, k)
	}
	return prev
}

func (s *Server) dispatch(ctx context.Context) {
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return
	}
	defer rollbackIfOpen(tx)
	n, version, err := loadNotify(ctx, tx, s.cfg.Epoch)
	if err != nil || !n.Hook && (!n.Mail || !n.Verified) {
		return
	}
	var ds dispatchState
	rev, err := readPreference(ctx, tx, "delivery", &ds)
	if err != nil {
		return
	}
	d, err := s.adminOverview(ctx, tx, "", "")
	if err != nil || tx.Rollback() != nil {
		return
	}
	active := d["incidents"].(map[string]string)
	old, _ := json.Marshal(ds)
	if ds.Epoch != s.cfg.Epoch {
		ds = dispatchState{Epoch: s.cfg.Epoch}
	}
	if n.Mail && n.Verified {
		ds.Mail = s.deliver(ctx, n, true, ds.Mail, active, version)
	}
	if n.Hook {
		ds.Hook = s.deliver(ctx, n, false, ds.Hook, active, version)
	}
	data, _ := json.Marshal(ds)
	if string(old) == string(data) {
		return
	}
	_, _ = s.store.db.ExecContext(ctx, "UPDATE instance_preferences SET revision=revision+1,value=? WHERE key='delivery' AND revision=? AND EXISTS(SELECT 1 FROM instance_preferences WHERE key='notify' AND CAST(revision AS TEXT)=?)", string(data), rev, version)
}

// RunMaintenance polls opted-in notification channels and invitation retention.
// The serve command owns cancellation and waits before closing its database.
func (s *Server) RunMaintenance(ctx context.Context) {
	if s.admin == nil || s.admin.origin == nil {
		return
	}
	tick := time.NewTicker(time.Minute)
	defer tick.Stop()
	for i := 0; ; i++ {
		if i%1440 == 0 {
			s.autoClean(ctx)
		}
		s.dispatch(ctx)
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
		}
	}
}
