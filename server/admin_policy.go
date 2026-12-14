package memo

import (
	"context"
	"database/sql"
	"errors"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

// The policy only narrows deployment capabilities. A zero auth limit inherits
// the process flag. No policy is conditional on the management UI being enabled.
type instancePolicy struct {
	Revision           int64  `json:"revision"`
	Name               string `json:"name"`
	RegistrationPaused bool   `json:"registrationPaused"`
	UploadsPaused      bool   `json:"uploadsPaused"`
	SharesPaused       bool   `json:"sharesPaused"`
	TextOnly           bool   `json:"textOnly"`
	Quota              int    `json:"quota"`
	Hours              int    `json:"hours"`
	Login              int    `json:"login"`
	Register           int    `json:"register"`
	BackupHours        int    `json:"backupHours"`
	Warning            int    `json:"warning"`
}

func loadPolicy(ctx context.Context, q querier) (*instancePolicy, error) {
	var p instancePolicy
	err := q.QueryRowContext(ctx, `SELECT revision,name,registration_paused,uploads_paused,shares_paused,text_only,
 quota_mib,invite_hours,login_failures,register_attempts,backup_hours,warning_percent FROM instance_policy WHERE singleton=1`).
		Scan(&p.Revision, &p.Name, &p.RegistrationPaused, &p.UploadsPaused, &p.SharesPaused, &p.TextOnly, &p.Quota, &p.Hours, &p.Login, &p.Register, &p.BackupHours, &p.Warning)
	return &p, err
}

func (p instancePolicy) valid() bool {
	return p.Revision > 0 && strings.TrimSpace(p.Name) != "" && utf8.RuneCountInString(p.Name) <= 60 &&
		strings.IndexFunc(p.Name, unicode.IsControl) < 0 && p.Quota >= 1 && p.Quota <= 2560 && p.Hours >= 1 && p.Hours <= 720 &&
		p.Login >= 0 && p.Login <= 100 && p.Register >= 0 && p.Register <= 100 && p.BackupHours >= 1 && p.BackupHours <= 720 && p.Warning >= 1 && p.Warning <= 100
}

func (p instancePolicy) save(ctx context.Context, tx *sql.Tx) error {
	if !p.valid() {
		return errInput
	}
	return changed(tx.ExecContext(ctx, `UPDATE instance_policy SET revision=revision+1,name=?,registration_paused=?,
 uploads_paused=?,shares_paused=?,text_only=?,quota_mib=?,invite_hours=?,login_failures=?,register_attempts=?,backup_hours=?,warning_percent=?
 WHERE singleton=1 AND revision=?`, strings.TrimSpace(p.Name), p.RegistrationPaused, p.UploadsPaused, p.SharesPaused, p.TextOnly, p.Quota, p.Hours, p.Login, p.Register, p.BackupHours, p.Warning, p.Revision))
}

func changed(result sql.Result, err error) error {
	if err != nil {
		return err
	}
	n, err := result.RowsAffected()
	if err == nil && n != 1 {
		return errConflict
	}
	return err
}

func (s *Server) uploadPolicy(ctx context.Context, q querier, user string) (int64, bool, error) {
	var quota int64
	var paused bool
	err := q.QueryRowContext(ctx, `SELECT COALESCE(NULLIF(l.quota_mib,0),p.quota_mib),p.uploads_paused
 FROM instance_policy p LEFT JOIN account_limits l ON l.user_id=? WHERE p.singleton=1`, user).Scan(&quota, &paused)
	quota <<= 20
	// A lower isolated lab budget remains a hard limit.
	if s.attachments.quota < attachmentAccountQuota {
		quota = min(quota, s.attachments.quota)
	}
	return quota, paused || s.attachments.paused, err
}

var (
	errConflict = errors.New("changed")
	errInput    = errors.New("invalid")
	errDenied   = errors.New("denied")
	errSession  = errors.New("session")
	errLimit    = errors.New("rate")
)

func audit(ctx context.Context, tx *sql.Tx, now, actor, action, target string) error {
	if _, err := tx.ExecContext(ctx, "INSERT INTO admin_audit(occurred_at,actor,action,target) VALUES(?,?,?,?)", now, actor, action, target); err != nil {
		return err
	}
	_, err := tx.ExecContext(ctx, "DELETE FROM admin_audit WHERE id<=(SELECT max(id)-2000 FROM admin_audit)")
	return err
}

// ClaimAdmin issues a short-lived, epoch-bound proof of host access. It cannot
// replace an existing administrator. Only the caller may display the code.
func (s *Store) ClaimAdmin(ctx context.Context, epoch string) (string, error) {
	code := randomToken()
	if !uuidPattern.MatchString(epoch) {
		return "", errInput
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return "", err
	}
	defer rollbackIfOpen(tx)
	now := s.now()
	err = changed(tx.ExecContext(ctx, `INSERT OR REPLACE INTO admin_claim SELECT 1,?,?,? WHERE NOT EXISTS(SELECT 1 FROM instance_admin)`, hash(code), epoch, stamp(now.Add(20*time.Minute))))
	if err == nil {
		err = audit(ctx, tx, stamp(now), "host", "claim", "")
	}
	if err != nil {
		return "", err
	}
	if err = tx.Commit(); err != nil {
		return "", err
	}
	return code, nil
}

// ResetAdminPassword performs host recovery without granting notebook credentials.
// Changing the generation invalidates browser sessions on their next request.
func (s *Store) ResetAdminPassword(ctx context.Context, password string) error {
	if !validPassword(password) {
		return errInput
	}
	phc := passwordHash(password)
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer rollbackIfOpen(tx)
	if err = changed(tx.ExecContext(ctx, "UPDATE instance_admin SET password_hash=?, generation=? WHERE singleton=1", phc, uuid())); err != nil {
		return err
	}
	if err = audit(ctx, tx, stamp(s.now()), "host", "reset", ""); err != nil {
		return err
	}
	return tx.Commit()
}

// ReportAdminJob records a host task outcome, never a path, command, log or
// archive. A failure preserves the last successful receipt for this epoch.
func (s *Store) ReportAdminJob(ctx context.Context, epoch, job, status string) error {
	switch job {
	case "backup", "offsite", "restore", "gc":
	default:
		return errInput
	}
	if !uuidPattern.MatchString(epoch) || status != "ok" && status != "failed" {
		return errInput
	}
	now := stamp(s.now())
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer rollbackIfOpen(tx)
	_, err = tx.ExecContext(ctx, `INSERT INTO admin_reports VALUES(?,?,?,?,CASE WHEN ?='ok' THEN ? END)
 ON CONFLICT(job) DO UPDATE SET epoch=excluded.epoch,reported_at=excluded.reported_at,status=excluded.status,
 last_success=CASE WHEN excluded.status='ok' THEN excluded.reported_at WHEN admin_reports.epoch=excluded.epoch THEN admin_reports.last_success END`, job, epoch, now, status, status, now)
	if err != nil {
		return err
	}
	if err = audit(ctx, tx, now, "host", status, job); err != nil {
		return err
	}
	return tx.Commit()
}
