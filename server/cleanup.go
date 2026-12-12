package memo

import (
	"database/sql"
	"errors"
	"io"
	"log"
)

// finishRead is for inputs that must be closed before accepting the result.
// Keep the original failure if there is one. Close errors can contain paths.
func finishRead(c io.Closer, result *error) {
	if err := c.Close(); err != nil {
		if *result == nil {
			*result = errors.New("could not close input")
		} else {
			reportCleanupError(err)
		}
	}
}

// A failed cleanup after publication or a response cannot undo that outcome.
// Record a fixed diagnostic without including filenames or driver messages.
func reportCleanupError(err error) {
	if err != nil {
		log.Print("resource cleanup failed")
	}
}

func rollbackIfOpen(tx *sql.Tx) {
	if err := tx.Rollback(); !errors.Is(err, sql.ErrTxDone) {
		reportCleanupError(err)
	}
}
