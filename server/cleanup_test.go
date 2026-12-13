package memo

import (
	"bytes"
	"errors"
	"log"
	"strings"
	"testing"
)

type failingReadClose struct{ calls int }

func (f *failingReadClose) Close() error {
	f.calls++
	return errors.New("synthetic-close-detail")
}

func TestFinishReadPreservesPrimaryErrorAndRedactsCleanup(t *testing.T) {
	var logs bytes.Buffer
	old := log.Writer()
	log.SetOutput(&logs)
	t.Cleanup(func() { log.SetOutput(old) })

	var result error
	reader := &failingReadClose{}
	finishRead(reader, &result)
	if result == nil || strings.Contains(result.Error(), "synthetic-close-detail") || reader.calls != 1 {
		t.Fatal("failed close must reject the result without leaking details")
	}
	original := errors.New("failed to read")
	result = original
	second := &failingReadClose{}
	finishRead(second, &result)
	if result != original || second.calls != 1 {
		t.Fatal("cleanup replaced the primary error or retried close")
	}
	if !strings.Contains(logs.String(), "resource cleanup failed") || strings.Contains(logs.String(), "synthetic-close-detail") {
		t.Fatal("expected only a fixed cleanup diagnostic")
	}
}
