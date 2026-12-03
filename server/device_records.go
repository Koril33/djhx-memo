package memo

import (
	"context"
	"database/sql"
	"errors"
)

// forgetDeviceRecord removes a revoked device from presentation, retaining its
// identity so an old credential cannot revive or an account claim its UUID.
func (s *Store) forgetDeviceRecord(ctx context.Context, actor identity, id string) error {
	if s.failpoint != nil {
		if err := s.failpoint("forget_device_before_transaction"); err != nil {
			return err
		}
	}
	tx, err := s.db.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer func() { _ = tx.Rollback() }()
	if err = validIdentity(ctx, tx, actor, stamp(s.now())); err != nil {
		return err
	}
	var revoked sql.NullString
	err = tx.QueryRowContext(ctx, "SELECT revoked_at FROM devices WHERE user_id=? AND id=?", actor.UserID, id).Scan(&revoked)
	if errors.Is(err, sql.ErrNoRows) {
		return apiError("NOT_FOUND")
	}
	if err != nil {
		return err
	}
	if !revoked.Valid {
		return apiError("DEVICE_NOT_REVOKED")
	}
	if _, err = tx.ExecContext(ctx, "UPDATE devices SET hidden_at=COALESCE(hidden_at,?) WHERE user_id=? AND id=?", stamp(s.now()), actor.UserID, id); err != nil {
		return err
	}
	if s.failpoint != nil {
		if err = s.failpoint("forget_device_before_commit"); err != nil {
			return err
		}
	}
	return tx.Commit()
}
