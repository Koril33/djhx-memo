package memo

import (
	"context"
	"database/sql"
	"encoding/json"
	"strconv"
	"time"
)

func readPreference(ctx context.Context, q querier, key string, dest any) (int64, error) {
	var rev int64
	var raw string
	err := q.QueryRowContext(ctx, "SELECT revision,value FROM instance_preferences WHERE key=?", key).Scan(&rev, &raw)
	if err != nil {
		return 0, err
	}
	return rev, json.Unmarshal([]byte(raw), dest)
}

func savePreference(ctx context.Context, tx *sql.Tx, key, version string, val any) error {
	data, err := json.Marshal(val)
	if err != nil {
		return err
	}
	return changed(tx.ExecContext(ctx, "UPDATE instance_preferences SET revision=revision+1,value=? WHERE key=? AND CAST(revision AS TEXT)=?", string(data), key, version))
}

type cleanupOptions struct {
	Enabled bool `json:"enabled"`
}

const oldInvites = "used_by IS NULL AND used_at IS NULL AND COALESCE(revoked_at,expires_at)<=?"

func pruneInvites(ctx context.Context, tx *sql.Tx, now time.Time, expected int) (string, error) {
	res, err := tx.ExecContext(ctx, "DELETE FROM invitations WHERE "+oldInvites, stamp(now.Add(-90*24*time.Hour)))
	if err != nil {
		return "", err
	}
	count, err := res.RowsAffected()
	if err != nil {
		return "", err
	}
	if count == 0 || expected >= 0 && int64(expected) != count {
		return "", errConflict
	}
	return strconv.FormatInt(count, 10), nil
}

func (s *Server) autoClean(ctx context.Context) {
	tx, err := s.store.db.BeginTx(ctx, nil)
	if err != nil {
		return
	}
	defer rollbackIfOpen(tx)
	var opt cleanupOptions
	if _, err = readPreference(ctx, tx, "cleanup", &opt); err != nil || !opt.Enabled {
		return
	}
	now := s.store.now()
	n, err := pruneInvites(ctx, tx, now, -1)
	if err == nil && audit(ctx, tx, stamp(now), "host", "prune", n) == nil {
		_ = tx.Commit()
	}
}

func inviteFilters(ctx context.Context, tx *sql.Tx, now time.Time) (adminData, error) {
	var history, prunable int
	var opt cleanupOptions
	rev, err := readPreference(ctx, tx, "cleanup", &opt)
	if err != nil {
		return nil, err
	}
	err = tx.QueryRowContext(ctx, "SELECT count(*),count(*) FILTER (WHERE "+oldInvites+") FROM invitations WHERE used_at IS NOT NULL OR revoked_at IS NOT NULL OR expires_at<=?", stamp(now.Add(-90*24*time.Hour)), stamp(now)).Scan(&history, &prunable)
	return adminData{"history": history, "prunable": prunable, "enabled": opt.Enabled, "version": strconv.FormatInt(rev, 10)}, err
}
