// Command memo-server runs the v1 HTTP service or a local administrative operation.
package main

import (
	"bufio"
	"context"
	"errors"
	"flag"
	"fmt"
	"log"
	"net"
	"net/http"
	"os"
	"os/exec"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"

	memo "git.djhx.site/koril/djhx-memo/server"
)

var commit = "unknown"

func main() {
	log.SetFlags(log.LstdFlags | log.LUTC)
	if e := run(os.Args[1:]); e != nil {
		log.Print(e)
		os.Exit(1)
	}
}
func run(args []string) error {
	if len(args) == 0 {
		return errors.New("usage: memo-server serve|admin-setup|admin-reset|admin-report|invite-create|invite-revoke|password-reset|backup|check|epoch-rotate|attachments-index|attachments-backup|attachments-verify|attachments-restore|attachments-auto-gc|share-count|share-revoke|share-clean [flags]")
	}
	command := args[0]
	if command == "version" {
		fmt.Printf("djhx-memo-server %s (%s)\n", version, commit)
		return nil
	}
	flags := flag.NewFlagSet(command, flag.ContinueOnError)
	database := flags.String("db", "./data/memo.db", "SQLite database path")
	epochFile := flags.String("epoch-file", "./runtime/epoch", "independent epoch metadata path")
	listen := flags.String("listen", "127.0.0.1:8080", "HTTP listen address")
	devHTTP := flags.Bool("dev-http", false, "explicitly permit development HTTP")
	webOrigin := flags.String("web-origin", "", "same-origin HTTPS browser address (empty disables Web)")
	webDir := flags.String("web-dir", "", "built Web assets directory for /app/")
	adminOrigin := flags.String("admin-origin", "", "management HTTPS origin or explicit HTTP IP origin (trusted networks only)")
	metricsFile := flags.String("metrics-token-file", "", "private read-only metrics token file")
	job := flags.String("job", "", "backup, offsite, restore or gc for admin-report")
	outcome := flags.String("outcome", "", "ok or failed for admin-report")
	proxies := flags.String("trusted-proxies", "127.0.0.1/32,::1/128", "comma-separated trusted proxy CIDRs (empty disables forwarding)")
	registrationDisabled := flags.Bool("registration-disabled", false, "disable invitation registration")
	loginFailures := flags.Int("login-failures", 5, "failed login threshold per IP/account per 15 minutes")
	registerAttempts := flags.Int("register-attempts", 5, "registration attempts per IP per hour")
	bootstrapDir := flags.String("bootstrap-dir", "", "exclusive private runtime directory for temporary snapshot pages")
	bootstrapUsers := flags.String("bootstrap-users", "", "explicit account UUID list or all for snapshot bootstrap (default off)")
	shareTextOnly := flags.Bool("share-text-only", false, "suspend public share images without disabling private attachments")
	shareOrigin := flags.String("share-origin", "", "public HTTPS origin for read-only note sharing (empty disables)")
	shareUsers := flags.String("share-users", "", "comma-separated user IDs allowed to share (empty allows all when enabled)")
	shareUser := flags.String("share-user", "", "account UUID for local sharing administration")
	shareNote := flags.String("share-note", "", "note UUID for local sharing administration")
	shareAll := flags.Bool("share-all", false, "select all accounts for sharing revocation")
	id := flags.String("id", "", "invitation ID for invite-revoke")
	username := flags.String("username", "", "account for interactive password-reset")
	output := flags.String("output", "", "new backup or restore destination")
	archive := flags.String("archive", "", "paired attachment archive for offline verify or restore")
	attachmentRoot := flags.String("attachments-dir", "", "absolute private attachment directory for serve or offline backup")
	attachmentUsers := flags.String("attachments-users", "", "explicit account UUID list or all for attachments (default off)")
	attachmentUploads := flags.Bool("attachments-uploads", false, "enable new attachment uploads for allowed accounts")
	ttl := flags.Duration("ttl", 7*24*time.Hour, "invitation lifetime")
	if e := flags.Parse(args[1:]); e != nil {
		return e
	}
	if flags.NArg() != 0 {
		return errors.New("unexpected positional arguments")
	}
	if command != "serve" && (*adminOrigin != "" || *metricsFile != "") || command != "admin-report" && (*job != "" || *outcome != "") {
		return errors.New("unexpected administration flags")
	}
	if command != "serve" && (*webOrigin != "" || *webDir != "") {
		return errors.New("web options are only accepted by serve")
	}
	ctx := context.Background()
	attachmentServing := command == "serve" && *attachmentRoot != ""
	if (attachmentServing || *attachmentUsers != "" || *attachmentUploads) &&
		(!attachmentServing || !filepath.IsAbs(*attachmentRoot) || *attachmentUsers == "") {
		return errors.New("attachment serving requires an absolute private directory and explicit account scope")
	}
	if command == "attachments-auto-gc" {
		gcCtx, cancel := context.WithTimeout(ctx, 90*time.Second)
		defer cancel()
		marked, retired, err := memo.CollectAttachmentsOffline(gcCtx, *database, *epochFile, *attachmentRoot, *archive)
		if err != nil {
			return errors.New("offline GC failed or paused; inspect backup, lock, root binding and reference index")
		}
		fmt.Printf("attachments-auto-gc marked=%d retired=%d\n", marked, retired)
		return nil
	}
	switch command {
	case "attachments-backup", "attachments-verify", "attachments-restore":
		adminCtx, cancel := signal.NotifyContext(ctx, syscall.SIGINT, syscall.SIGTERM)
		defer cancel()
		if command == "attachments-backup" {
			return memo.BackupAttachmentsOffline(adminCtx, *database, *epochFile, *attachmentRoot, *output)
		}
		if command == "attachments-verify" {
			return memo.VerifyAttachmentBackup(adminCtx, *archive)
		}
		return memo.RestoreAttachmentsOffline(adminCtx, *archive, *output)
	}
	if *archive != "" || (*attachmentRoot != "" && command != "serve") {
		return errors.New("attachment archive paths are only accepted by offline attachment commands")
	}
	if command == "attachments-index" {
		lock, err := memo.LockEpoch(*epochFile)
		if err != nil {
			return err
		}
		defer func() {
			if lock.Close() != nil {
				log.Print("could not close attachment index lock")
			}
		}()
		if _, err = os.Stat(*database); err != nil {
			return err
		}
		if _, err = memo.LoadEpoch(*epochFile, true); err != nil {
			return err
		}
		store, err := memo.Open(*database)
		if err != nil {
			return err
		}
		defer func() {
			if store.Close() != nil {
				log.Print("could not close attachment index store")
			}
		}()
		adminCtx, cancel := signal.NotifyContext(ctx, syscall.SIGINT, syscall.SIGTERM)
		defer cancel()
		indexed, incomplete, err := store.RebuildAttachmentReferences(adminCtx)
		if err == nil {
			fmt.Printf("attachments-index indexed=%d incomplete=%d\n", indexed, incomplete)
		}
		return err
	}
	if command == "epoch-rotate" {
		lock, e := memo.LockEpoch(*epochFile)
		if e != nil {
			return e
		}
		defer func() { _ = lock.Close() }()
		v, e := memo.RotateEpoch(*epochFile)
		if e == nil {
			fmt.Println(v)
		}
		return e
	}
	var epoch string
	var lock *os.File
	if command == "serve" {
		var e error
		lock, e = memo.LockEpoch(*epochFile)
		if e != nil {
			return e
		}
		defer func() { _ = lock.Close() }()
		_, statErr := os.Stat(*database)
		if statErr != nil && !errors.Is(statErr, os.ErrNotExist) {
			return statErr
		}
		epoch, e = memo.LoadEpoch(*epochFile, statErr == nil)
		if e != nil {
			return e
		}
		if !*devHTTP {
			host, _, e := net.SplitHostPort(*listen)
			if e != nil {
				return e
			}
			ip := net.ParseIP(host)
			if ip == nil || !ip.IsLoopback() {
				return errors.New("production listener must be loopback; put HTTPS reverse proxy in front")
			}
		}
	}
	fresh := false
	if command != "serve" {
		switch command {
		case "invite-create", "invite-revoke", "password-reset", "backup", "check", "share-count", "share-revoke", "share-clean", "admin-setup", "admin-reset", "admin-report":
		default:
			return errors.New("unknown command")
		}
		// Fresh administrative initialization also establishes independent metadata,
		// so generating the first invitation before serve is safe.
		if _, statErr := os.Stat(*database); errors.Is(statErr, os.ErrNotExist) {
			if command != "invite-create" && command != "admin-setup" {
				return errors.New("database does not exist")
			}
			initialLock, err := memo.LockEpoch(*epochFile)
			if err != nil {
				return err
			}
			defer func() { _ = initialLock.Close() }()
			if _, err = os.Stat(*database); !errors.Is(err, os.ErrNotExist) {
				return errors.New("database changed during setup")
			}
			fresh = true
			_, err = memo.LoadEpoch(*epochFile, false)
			if err != nil {
				return err
			}
		} else if statErr != nil {
			return errors.New("database is inaccessible")
		} else if strings.HasPrefix(command, "admin-") {
			if _, err := memo.LoadEpoch(*epochFile, true); err != nil {
				return err
			}
		}
	}
	if e := os.MkdirAll(filepath.Dir(*database), 0700); e != nil {
		return e
	}
	openStore := memo.Open
	if attachmentServing {
		openStore = memo.OpenAttachmentStore
	} else if command == "backup" || command == "check" || strings.HasPrefix(command, "admin-") && !fresh {
		openStore = memo.OpenForMaintenance
	}
	store, e := openStore(*database)
	if e != nil {
		return e
	}
	defer func() { _ = store.Close() }()
	switch command {
	case "serve":
		trusted := []string{}
		if *proxies != "" {
			trusted = strings.Split(*proxies, ",")
		}
		var pilot []string
		if *bootstrapUsers != "" {
			pilot = strings.Split(*bootstrapUsers, ",")
		}
		var sharePilot []string
		if *shareUsers != "" {
			sharePilot = strings.Split(*shareUsers, ",")
		}
		var attachmentPilot []string
		if attachmentServing {
			attachmentPilot = strings.Split(*attachmentUsers, ",")
		}
		api, e := memo.New(store, memo.Config{
			Epoch: epoch, DevHTTP: *devHTTP, TrustedProxies: trusted, RegistrationDisabled: *registrationDisabled,
			LoginFailures: *loginFailures, RegisterAttempts: *registerAttempts, BootstrapDir: *bootstrapDir,
			BootstrapUsers: pilot, ShareOrigin: *shareOrigin, ShareTextOnly: *shareTextOnly, ShareUsers: sharePilot,
			AttachmentsDir: *attachmentRoot, AttachmentsUsers: attachmentPilot,
			AttachmentsUploadsEnabled: *attachmentUploads,
			WebOrigin:                 *webOrigin, WebDir: *webDir,
			AdminOrigin: *adminOrigin, MetricsFile: *metricsFile, Build: version + " (" + commit + ")",
		})
		if e != nil {
			return e
		}
		if e = api.RecordGCInstance(*epochFile); e != nil {
			_ = api.Shutdown(ctx)
			return errors.New("unable to record live attachment instance")
		}
		server := &http.Server{Addr: *listen, Handler: api.Handler(), ReadHeaderTimeout: 10 * time.Second, ReadTimeout: 30 * time.Second, IdleTimeout: 60 * time.Second, MaxHeaderBytes: 16 * 1024}
		stopped := make(chan os.Signal, 1)
		signal.Notify(stopped, syscall.SIGINT, syscall.SIGTERM)
		defer signal.Stop(stopped)
		worker, stopWorker := context.WithCancel(ctx)
		finished := make(chan struct{})
		go func() { defer close(finished); api.RunMaintenance(worker) }()
		defer func() { stopWorker(); <-finished }()
		done := make(chan error, 1)
		go func() { done <- server.ListenAndServe() }()
		log.Printf("memo-server listening on %s", *listen)
		select {
		case err := <-done:
			_ = api.Shutdown(ctx)
			if errors.Is(err, http.ErrServerClosed) {
				return nil
			}
			return err
		case <-stopped:
			shutdownCtx, cancel := context.WithTimeout(context.Background(), 15*time.Second)
			defer cancel()
			_ = api.Shutdown(shutdownCtx)
			return server.Shutdown(shutdownCtx)
		}
	case "admin-setup", "admin-report":
		epoch, err := memo.LoadEpoch(*epochFile, true)
		if err != nil {
			return err
		}
		if command == "admin-report" {
			if err = store.ReportAdminJob(ctx, epoch, *job, *outcome); err != nil {
				return errors.New("could not record maintenance outcome")
			}
			return nil
		}
		code, err := store.ClaimAdmin(ctx, epoch)
		if err != nil {
			return errors.New("cannot issue setup code; check administrator and database")
		}
		fmt.Println(code)
		return nil
	case "admin-reset":
		password, err := readPassword()
		if err != nil {
			return err
		}
		if err = store.ResetAdminPassword(ctx, password); err != nil {
			return errors.New("administrator password reset failed")
		}
		return nil
	case "invite-create":
		invite, code, e := store.CreateInvitation(ctx, *ttl)
		if e == nil {
			fmt.Printf("invitation_id=%s\ninvite_code=%s\n", invite, code)
		}
		return e
	case "invite-revoke":
		return store.RevokeInvitation(ctx, *id)
	case "password-reset":
		if *username == "" {
			return errors.New("--username is required")
		}
		password, e := readPassword()
		if e != nil {
			return e
		}
		return store.ResetPassword(ctx, *username, password)
	case "backup":
		if *output == "" {
			return errors.New("--output is required")
		}
		return store.Backup(ctx, *output)
	case "check":
		return store.IntegrityCheck(ctx)
	case "share-count", "share-revoke", "share-clean":
		if command == "share-revoke" && (*shareAll == (*shareUser != "")) {
			return errors.New("select --share-user or --share-all to revoke shares")
		}
		activeEpoch, err := memo.LoadEpoch(*epochFile, true)
		if err != nil {
			return err
		}
		var count int64
		if command == "share-clean" {
			count, err = store.CleanShares(ctx, activeEpoch)
		} else {
			count, err = store.AdminShares(ctx, activeEpoch, *shareUser, *shareNote, command == "share-revoke")
		}
		if err == nil {
			fmt.Printf("%s count=%d\n", command, count)
		}
		return err
	default:
		return errors.New("unknown command")
	}
}
func readPassword() (string, error) {
	tty, e := os.OpenFile("/dev/tty", os.O_RDWR, 0)
	if e != nil {
		return "", errors.New("password reset requires an interactive terminal")
	}
	defer func() { _ = tty.Close() }()
	stateCmd := exec.Command("stty", "-g")
	stateCmd.Stdin = tty
	state, e := stateCmd.Output()
	if e != nil {
		return "", errors.New("unable to read terminal settings")
	}
	set := exec.Command("stty", "-echo")
	set.Stdin = tty
	if e = set.Run(); e != nil {
		return "", e
	}
	defer func() {
		restore := exec.Command("stty", strings.TrimSpace(string(state)))
		restore.Stdin = tty
		_ = restore.Run()
		_, _ = fmt.Fprintln(tty)
	}()
	_, _ = fmt.Fprint(tty, "New password (12-128 characters): ")
	reader := bufio.NewReader(tty)
	first, e := reader.ReadString('\n')
	if e != nil {
		return "", e
	}
	_, _ = fmt.Fprint(tty, "\nConfirm password: ")
	second, e := reader.ReadString('\n')
	if e != nil {
		return "", e
	}
	first = strings.TrimSuffix(strings.TrimSuffix(first, "\n"), "\r")
	second = strings.TrimSuffix(strings.TrimSuffix(second, "\n"), "\r")
	if first != second {
		return "", errors.New("passwords do not match")
	}
	return first, nil
}
