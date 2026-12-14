package memo

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"sync"
	"testing"
)

func deviceLogin(t *testing.T, env *testEnv, user, id string) Session {
	t.Helper()
	status, raw, _ := env.request("POST", "/v1/auth/login", "", map[string]string{"username": user, "password": "correct long password", "device_id": id, "device_name": "Device record fixture"})
	var s Session
	if status != 200 || json.Unmarshal(raw, &s) != nil {
		t.Fatal("fixture login", status)
	}
	return s
}

func TestDeviceRemovalSharedScenarios(t *testing.T) {
	raw, err := os.ReadFile("../spec/conformance/device-removal.json")
	if err != nil {
		t.Fatal(err)
	}
	var suite struct {
		Cases []struct {
			ID     string `json:"id"`
			Target string `json:"target"`
			HTTP   int    `json:"http"`
			Code   string `json:"code"`
		} `json:"cases"`
	}
	if err = json.Unmarshal(raw, &suite); err != nil {
		t.Fatal(err)
	}
	for _, scenario := range suite.Cases {
		t.Run(scenario.ID, func(t *testing.T) {
			env := setup(t)
			a := env.account(t, "records-owner")
			b := env.account(t, "records-other")
			target := deviceLogin(t, env, "records-owner", uuid())
			id := target.DeviceID
			switch scenario.Target {
			case "revoked", "hidden", "reauthorized":
				if code, _, _ := env.request("DELETE", "/v1/devices/"+id, a.Token, nil); code != 204 {
					t.Fatal(code)
				}
				if scenario.Target != "revoked" {
					if code, _, _ := env.request("DELETE", "/v1/devices/"+id+"/record", a.Token, nil); code != 204 {
						t.Fatal(code)
					}
				}
				if scenario.Target == "reauthorized" {
					target = deviceLogin(t, env, "records-owner", id)
				}
			case "other_account":
				id = b.DeviceID
			case "missing":
				id = uuid()
			}
			code, body, _ := env.request("DELETE", "/v1/devices/"+id+"/record", a.Token, nil)
			if code != scenario.HTTP {
				t.Fatalf("status %d want %d", code, scenario.HTTP)
			}
			if scenario.Code != "" {
				var r struct {
					Error APIError `json:"error"`
				}
				if json.Unmarshal(body, &r) != nil || r.Error.Code != scenario.Code {
					t.Fatal("incorrect error code")
				}
			}
			code, body, _ = env.request("GET", "/v1/devices", a.Token, nil)
			var list struct {
				Devices []struct {
					ID        string `json:"id"`
					CanRemove bool   `json:"can_remove"`
				} `json:"devices"`
			}
			if code != 200 || json.Unmarshal(body, &list) != nil {
				t.Fatal("list failed")
			}
			found := false
			for _, d := range list.Devices {
				if d.ID == id {
					found = true
				}
			}
			if code == 200 && scenario.HTTP == 204 && found {
				t.Fatal("removed record still visible")
			}
			if scenario.Target == "reauthorized" && !found {
				t.Fatal("new login hidden")
			}
			if scenario.HTTP == 204 {
				if code, _, _ := env.request("GET", "/v1/sync/status", target.Token, nil); code != 401 {
					t.Fatal("revoked credential revived")
				}
			}
		})
	}
}

func TestDeviceRemovalRollbackAndActorFence(t *testing.T) {
	env := setup(t)
	a := env.account(t, "record-fence")
	target := deviceLogin(t, env, "record-fence", uuid())
	path := "/v1/devices/" + target.DeviceID + "/record"
	if code, _, _ := env.request("DELETE", "/v1/devices/"+target.DeviceID, a.Token, nil); code != 204 {
		t.Fatal(code)
	}
	env.store.failpoint = func(point string) error {
		if point == "forget_device_before_commit" {
			return errors.New("synthetic rollback")
		}
		return nil
	}
	if code, _, _ := env.request("DELETE", path, a.Token, nil); code != 500 {
		t.Fatal(code)
	}
	var hidden sql.NullString
	if err := env.store.db.QueryRow("SELECT hidden_at FROM devices WHERE id=?", target.DeviceID).Scan(&hidden); err != nil {
		t.Fatal(err)
	}
	if hidden.Valid {
		t.Fatal("failed commit hidden")
	}
	entered, release := make(chan struct{}), make(chan struct{})
	env.store.failpoint = func(point string) error {
		if point == "forget_device_before_transaction" {
			close(entered)
			<-release
		}
		return nil
	}
	done := make(chan int, 1)
	go func() { code, _, _ := env.request("DELETE", path, a.Token, nil); done <- code }()
	<-entered
	_ = deviceLogin(t, env, "record-fence", a.DeviceID) // Replaces the actor after middleware authentication.
	close(release)
	if code := <-done; code != 401 {
		t.Fatal("obsolete actor allowed", code)
	}
	env.store.failpoint = nil
	if err := env.store.db.QueryRow("SELECT hidden_at FROM devices WHERE id=?", target.DeviceID).Scan(&hidden); err != nil {
		t.Fatal(err)
	}
	if hidden.Valid {
		t.Fatal("old actor changed record")
	}
}

func TestDeviceRemovalRacesLogin(t *testing.T) {
	env := setup(t)
	a := env.account(t, "record-race")
	actor := env.identity(t, a)
	target := deviceLogin(t, env, "record-race", uuid())
	for range 10 {
		if code, _, _ := env.request("DELETE", "/v1/devices/"+target.DeviceID, a.Token, nil); code != 204 {
			t.Fatal(code)
		}
		var wg sync.WaitGroup
		wg.Add(2)
		start := make(chan struct{})
		var removed error
		var fresh Session
		go func() {
			defer wg.Done()
			<-start
			removed = env.store.forgetDeviceRecord(context.Background(), actor, target.DeviceID)
		}()
		go func() { defer wg.Done(); <-start; fresh = deviceLogin(t, env, "record-race", target.DeviceID) }()
		close(start)
		wg.Wait()
		if removed != nil {
			var api *APIError
			if !errors.As(removed, &api) || api.Code != "DEVICE_NOT_REVOKED" {
				t.Fatal(removed)
			}
		}
		var hidden sql.NullString
		if err := env.store.db.QueryRow("SELECT hidden_at FROM devices WHERE id=?", target.DeviceID).Scan(&hidden); err != nil {
			t.Fatal(err)
		}
		if hidden.Valid {
			t.Fatal("new login hidden")
		}
		if code, _, _ := env.request("GET", "/v1/sync/status", fresh.Token, nil); code != 200 {
			t.Fatal(code)
		}
		if code, _, _ := env.request("GET", "/v1/sync/status", target.Token, nil); code != 401 {
			t.Fatal("old credential valid")
		}
		target = fresh
	}
}

// Reconstruct historical fixtures before exercising the real migration chain.
const dropAdminFixture = "DROP TABLE instance_preferences; DROP TABLE admin_reports; DROP TABLE admin_audit; DROP TABLE account_limits; DROP TABLE instance_policy; DROP TABLE admin_claim; DROP TABLE instance_admin; "

func TestDeviceRecordMigrationPreservesIdentity(t *testing.T) {
	path := filepath.Join(t.TempDir(), "memo.db")
	s, err := Open(path)
	if err != nil {
		t.Fatal(err)
	}
	// Reconstruct schema7 before testing the actual appended migration.
	if _, err = s.db.Exec(dropAdminFixture + "ALTER TABLE devices DROP COLUMN hidden_at; DELETE FROM schema_migrations WHERE version IN(8,9,10); PRAGMA user_version=7"); err != nil {
		t.Fatal(err)
	}
	if _, err = s.db.Exec("INSERT INTO users VALUES('fixture','fixture','unused','stamp'); INSERT INTO devices(id,user_id,name,token_hash,created_at,expires_at,revoked_at) VALUES('device','fixture','fixture','hash','stamp','stamp','revoked')"); err != nil {
		t.Fatal(err)
	}
	if err = s.Close(); err != nil {
		t.Fatal(err)
	}
	s, err = Open(path)
	if err != nil {
		t.Fatal(err)
	}
	defer checkClose(t, s)
	var owner, hash, revoked string
	var hidden sql.NullString
	if err = s.db.QueryRow("SELECT user_id,token_hash,revoked_at,hidden_at FROM devices WHERE id='device'").Scan(&owner, &hash, &revoked, &hidden); err != nil || owner != "fixture" || hash != "hash" || revoked != "revoked" || hidden.Valid {
		t.Fatal("migration changed identity")
	}
	var version int
	if err = s.db.QueryRow("PRAGMA user_version").Scan(&version); err != nil {
		t.Fatal(err)
	}
	if version != 10 {
		t.Fatal(version)
	}
}

func TestWebDeviceRecordRemovalBoundaries(t *testing.T) {
	env := setupWebTest(t)
	session, cookie, _ := env.webAccount(t, "web-records")
	path := "/web-api/v1/devices/" + session.DeviceID + "/record"
	for _, origin := range []string{"", "https://unrelated.invalid"} {
		if status, _, _ := env.request(t, "DELETE", path, origin, cookie, session.Tag, nil); status != 403 {
			t.Fatal("origin allowed", status)
		}
	}
	if status, _, _ := env.request(t, "DELETE", path, env.server.URL, cookie, "", nil); status != 401 {
		t.Fatal("missing binding allowed", status)
	}
	if status, _, _ := env.request(t, "DELETE", path, env.server.URL, cookie, session.Tag, nil); status != 409 {
		t.Fatal("active target", status)
	}
	status, raw, _ := env.request(t, "POST", "/v1/auth/login", "", nil, "", authRequest{Username: "web-records", Password: "web testing password", DeviceID: uuid(), DeviceName: "Native target"})
	var target Session
	if status != 200 || json.Unmarshal(raw, &target) != nil {
		t.Fatal("native target login", status)
	}
	targetPath := "/web-api/v1/devices/" + target.DeviceID
	if status, _, _ := env.request(t, "DELETE", targetPath, env.server.URL, cookie, session.Tag, nil); status != 204 {
		t.Fatal("Web revoke", status)
	}
	for range 2 {
		if status, _, _ := env.request(t, "DELETE", targetPath+"/record", env.server.URL, cookie, session.Tag, nil); status != 204 {
			t.Fatal("Web record removal", status)
		}
	}
	status, raw, _ = env.request(t, "GET", "/web-api/v1/devices", "", cookie, session.Tag, nil)
	if status != 200 || bytes.Contains(raw, []byte(target.DeviceID)) {
		t.Fatal("Web list retained removed row")
	}
	_, otherCookie, _ := env.webAccount(t, "web-other")
	if status, _, _ := env.request(t, "DELETE", path, env.server.URL, otherCookie, session.Tag, nil); status != 401 {
		t.Fatal("binding crossed session", status)
	}
	// An independent native actor of the same account can remove the revoked browser row.
	token := deviceToken(false)
	if _, err := env.store.db.Exec("INSERT INTO devices(id,user_id,name,token_hash,created_at,expires_at) VALUES(?,?,?,?,?,?)", uuid(), session.UserID, "native", hash(token), stamp(env.store.now()), "2099-01-01T00:00:00Z"); err != nil {
		t.Fatal(err)
	}
	a, err := env.store.authenticateDevice(context.Background(), token)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = env.store.revokeCredential(context.Background(), a, session.DeviceID); err != nil {
		t.Fatal(err)
	}
	if err = env.store.forgetDeviceRecord(context.Background(), a, session.DeviceID); err != nil {
		t.Fatal(err)
	}
	if status, _, _ := env.request(t, "DELETE", path, env.server.URL, cookie, session.Tag, nil); status != 401 {
		t.Fatal("revoked cookie allowed", status)
	}
}
