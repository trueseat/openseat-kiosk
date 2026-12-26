//! Runs the real server and the real CLI, with a tablet that sends what the
//! FreeKiosk app sends (`CloudSyncService.ts` and `CloudCommandService.ts`).

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const ADMIN: &str = "test-admin-token-0123456789-abcdefghij";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nnot really an image";

struct Server {
    child: Child,
    url: String,
    dir: PathBuf,
}

fn new_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kiosk-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Server {
    fn start() -> Self {
        Self::start_in(new_dir())
    }

    fn start_in(dir: PathBuf) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_openseat-kiosk-server"))
            .args(["--listen", "127.0.0.1:0", "--data-dir"])
            .arg(&dir)
            .env("KIOSK_ADMIN_TOKEN", ADMIN)
            .env("NO_COLOR", "1")
            .env_remove("OPENSEAT_SOCKET")
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut log = BufReader::new(child.stderr.take().unwrap());
        let mut line = String::new();
        while !line.contains("address=") {
            line.clear();
            assert!(log.read_line(&mut line).unwrap() > 0, "the server stopped");
        }
        let address = line.split("address=").nth(1).unwrap().trim();
        let url = format!("http://{address}");
        thread::spawn(move || std::io::copy(&mut log, &mut std::io::sink()));
        Self { child, url, dir }
    }

    /// Stops the server and starts it again on the same data.
    fn restart(mut self) -> Self {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        Self::start_in(std::mem::take(&mut self.dir))
    }

    fn cli(&self, args: &[&str]) -> Output {
        self.cli_with(args, "", ADMIN)
    }

    fn cli_with(&self, args: &[&str], input: &str, token: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_openseat-kiosk"))
            .args(args)
            .env("KIOSK_SERVER", &self.url)
            .env("KIOSK_ADMIN_TOKEN", token)
            .env("NO_PROXY", "127.0.0.1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }

    /// Runs the CLI, which must succeed, and gives its answer.
    fn ok(&self, args: &[&str]) -> Value {
        answer(self.cli(args))
    }

    /// Runs the CLI, which must fail with `code`, and gives its error.
    fn err(&self, code: i32, args: &[&str]) -> Value {
        error(self.cli(args), code)
    }

    fn enroll(&self, token: &str) -> (u16, Value) {
        let body = json!({
            "token": token,
            "device_info": {
                "model": "SM-X200", "manufacturer": "samsung", "android_version": "14",
                "app_version": "2.2.1", "serial_number": "", "capabilities": ["screenshot"],
                "form_factor": "tablet",
            },
        });
        call(
            "POST",
            &format!("{}/api/v1/devices/enroll/", self.url),
            None,
            Some(body),
        )
    }

    fn tablet(&self, name: &str) -> Tablet {
        let token = self.ok(&["token", "create", "--name", name]);
        let (status, body) = self.enroll(token["token"].as_str().unwrap());
        assert_eq!(status, 200, "{body}");
        Tablet::new(&self.url, &body)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if !self.dir.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
}

fn answer(output: Output) -> Value {
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{error}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error(output: Output, code: i32) -> Value {
    let text = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(code), "{text}");
    assert!(output.stdout.is_empty());
    serde_json::from_str(&text).unwrap()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into()
}

fn call(method: &str, url: &str, key: Option<&str>, body: Option<Value>) -> (u16, Value) {
    let mut request = ureq::http::Request::builder().method(method).uri(url);
    if let Some(key) = key {
        request = request.header("Authorization", format!("Bearer {key}"));
    }
    let text = body.map(|b| b.to_string()).unwrap_or_default();
    if !text.is_empty() {
        request = request.header("Content-Type", "application/json");
    }
    let mut answer = agent().run(request.body(text).unwrap()).unwrap();
    let status = answer.status().as_u16();
    let text = answer.body_mut().read_to_string().unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

/// A tablet that behaves as the app does.
#[derive(Clone)]
struct Tablet {
    server: String,
    id: String,
    key: String,
    version: i64,
    config: Value,
    pin: Option<String>,
}

impl Tablet {
    fn new(server: &str, enrolled: &Value) -> Self {
        Self {
            server: server.into(),
            id: enrolled["device_id"].as_str().unwrap().into(),
            key: enrolled["api_key"].as_str().unwrap().into(),
            version: 0,
            config: json!({
                "general": { "url": "", "autoReload": false, "printOrigins": null },
                "display": { "defaultBrightness": 0.5 },
                "security": { "kioskEnabled": false },
                "advanced": { "mqtt": { "port": 1883 } },
            }),
            pin: None,
        }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let url = format!("{}/api/v1/{path}", self.server);
        call(method, &url, Some(&self.key), body)
    }

    /// One heartbeat, applied as `sendHeartbeat` applies it.
    fn beat(&mut self) -> Value {
        let body = json!({
            "battery": { "level": 81, "charging": true },
            "display": { "screen_on": true, "brightness": 50 },
            "app": { "current_url": self.config["general"]["url"], "kiosk_mode": true },
            "config": self.config,
            "config_version": self.version,
            "config_updated_at": "2026-01-01T00:00:00.000Z",
            "sensitive_config": { "pin": null, "mqttPassword": "tablet-secret" },
        });
        let path = format!("devices/{}/heartbeat/", self.id);
        let (status, answer) = self.call("POST", &path, Some(body));
        assert_eq!(status, 200, "{answer}");
        if answer["sync_action"] == "apply" && answer["config"].is_object() {
            join(&mut self.config, &answer["config"]);
            if let Some(pin) = answer["sensitive_config"]["pin"].as_str() {
                self.pin = Some(pin.into());
            }
            self.version = answer["config_version"].as_i64().unwrap();
        }
        answer
    }

    /// Fetches the waiting commands and answers each.
    fn work(&self, fails: Option<&str>) -> Vec<Value> {
        let (status, updates) = self.call("GET", &format!("devices/{}/updates/", self.id), None);
        assert_eq!((status, updates), (200, json!([])));
        let (_, body) = self.call("GET", &format!("devices/{}/commands/", self.id), None);
        let commands = body["commands"].as_array().unwrap().clone();
        for command in &commands {
            if command["type"] == "screenshot" {
                assert_eq!(self.upload(PNG), 200);
            }
            let outcome = match fails {
                None => {
                    json!({ "status": "success", "result": { "executed": true }, "error_message": "" })
                }
                Some(why) => json!({ "status": "error", "result": null, "error_message": why }),
            };
            let path = format!("commands/{}/result/", command["id"].as_str().unwrap());
            assert_eq!(self.call("POST", &path, Some(outcome)).0, 200);
        }
        commands
    }

    fn upload(&self, image: &[u8]) -> u16 {
        let mut body = b"--XX\r\nContent-Disposition: form-data; name=\"image\"; \
            filename=\"screenshot.png\"\r\nContent-Type: image/png\r\n\r\n"
            .to_vec();
        body.extend_from_slice(image);
        body.extend_from_slice(
            b"\r\n--XX\r\nContent-Disposition: form-data; name=\"captured_at\"\r\n\r\n\
              2026-01-01T00:00:00Z\r\n--XX--\r\n",
        );
        agent()
            .post(format!(
                "{}/api/v1/devices/{}/screenshot/",
                self.server, self.id
            ))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "multipart/form-data; boundary=XX")
            .send(&body[..])
            .unwrap()
            .status()
            .as_u16()
    }

    /// Reports until a command arrives, and answers it, beside the test.
    fn work_later(&self, fails: Option<&'static str>) -> thread::JoinHandle<Vec<Value>> {
        let mut tablet = self.clone();
        thread::spawn(move || {
            let start = Instant::now();
            while tablet.beat()["pending_commands"] == 0 {
                assert!(start.elapsed() < Duration::from_secs(20), "no command came");
                thread::sleep(Duration::from_millis(50));
            }
            tablet.work(fails)
        })
    }
}

fn join(base: &mut Value, change: &Value) {
    match (base, change) {
        (Value::Object(base), Value::Object(change)) => {
            for (key, value) in change {
                join(base.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
        (base, change) => *base = change.clone(),
    }
}

#[test]
fn a_tablet_enrolls_with_its_settings_and_pin() {
    let server = Server::start();
    let args = [
        "token",
        "create",
        "--name",
        "lobby",
        "--url",
        "https://example.com/menu",
        "--set",
        "security.kioskEnabled=true",
        "--pin-stdin",
        "--qr",
    ];
    let output = server.cli_with(&args, "2468\n", ADMIN);
    assert!(String::from_utf8_lossy(&output.stderr).contains('█'));
    let made = answer(output);
    let token = made["token"].as_str().unwrap();
    // What the app's scanner accepts: ^[A-Za-z0-9]{4,32}$.
    assert!((4..=32).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_alphanumeric()));
    let code: Value = serde_json::from_str(made["qr_text"].as_str().unwrap()).unwrap();
    assert_eq!(code, json!({ "url": server.url, "token": token }));
    assert!(made.get("warning").is_none());
    // The app refuses an adb command without a PIN. Ours is not shown.
    let adb = made["adb"].as_str().unwrap();
    assert!(adb.contains("--es pin PIN ") && !made.to_string().contains("2468"));
    assert_eq!(server.ok(&["token", "list"])["tokens"][0]["name"], "lobby");

    let (status, body) = server.enroll(token);
    assert_eq!(status, 200);
    assert!(body["organization_name"].is_string());
    // The token works once, and the refusal is text the app can show.
    let (status, again) = server.enroll(token);
    assert_eq!(status, 400);
    assert!(again["error"].is_string());
    assert_eq!(server.ok(&["token", "list"])["tokens"], json!([]));

    let mut tablet = Tablet::new(&server.url, &body);
    let first = tablet.beat();
    assert_eq!(first["sync_action"], "apply");
    assert!(first["server_time"].as_str().unwrap().ends_with('Z'));
    assert_eq!(tablet.config["general"]["url"], "https://example.com/menu");
    assert_eq!(tablet.config["security"]["kioskEnabled"], true);
    assert_eq!(tablet.pin.as_deref(), Some("2468"));
    assert_eq!(
        server.ok(&["device", "show", "lobby"])["config_pending"],
        true
    );

    let second = tablet.beat();
    assert_eq!(second["sync_action"], "none");
    let shown = server.ok(&["device", "show", "lobby"]);
    assert_eq!(shown["config_pending"], false);
    assert_eq!(shown["online"], true);
    assert_eq!(shown["battery"], 81);
    assert_eq!(shown["current_url"], "https://example.com/menu");
}

#[test]
fn settings_reach_the_tablet_and_only_once() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    tablet.beat();

    server.ok(&[
        "config",
        "set",
        "lobby",
        "general.url=https://a.example",
        "--no-wait",
    ]);
    server.ok(&[
        "config",
        "set",
        "lobby",
        "display.defaultBrightness=0.8",
        "--no-wait",
    ]);
    let pin = server.cli_with(&["config", "pin", "lobby", "--no-wait"], "1357", ADMIN);
    assert_eq!(answer(pin)["config_version"], 3);
    let waiting = server.ok(&["config", "get", "lobby"]);
    assert_eq!(waiting["pending"]["general"]["url"], "https://a.example");
    assert_eq!(waiting["pending_secrets"], json!(["pin"]));
    assert!(!waiting.to_string().contains("1357"));

    // An answer that is lost is given again.
    let mut lost = tablet.clone();
    lost.beat();
    tablet.beat();
    assert_eq!(tablet.config["general"]["url"], "https://a.example");
    assert_eq!(tablet.config["display"]["defaultBrightness"], 0.8);
    assert_eq!(tablet.config["general"]["autoReload"], false);
    assert_eq!(tablet.pin.as_deref(), Some("1357"));

    // A change made on the tablet itself is kept, and is seen here.
    tablet.config["general"]["url"] = "https://local.example".into();
    assert_eq!(tablet.beat()["sync_action"], "none");
    let url = server.ok(&["config", "get", "lobby", "general.url"]);
    assert_eq!(url, "https://local.example");
    assert_eq!(
        server.ok(&["config", "get", "lobby"])["pending"],
        Value::Null
    );

    // Mistakes are found before they reach the tablet.
    server.err(2, &["config", "set", "lobby", "general.ulr=x"]);
    server.err(2, &["config", "set", "lobby", "general.autoReload=yes"]);
    server.err(2, &["config", "set", "lobby", "url=x"]);
    server.err(3, &["config", "get", "lobby", "general.ulr"]);
    server.ok(&[
        "config",
        "set",
        "lobby",
        "general.new=1",
        "--force",
        "--no-wait",
    ]);

    let late = server.err(
        6,
        &["config", "set", "lobby", "general.url=x", "--timeout", "0"],
    );
    assert_eq!(late["code"], "timeout");
}

#[test]
fn a_restored_older_database_does_not_swallow_changes() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    tablet.version = 7;
    tablet.beat();
    let made = server.ok(&["config", "set", "lobby", "general.url=x", "--no-wait"]);
    assert_eq!(made["config_version"], 8);
    tablet.beat();
    assert_eq!(tablet.config["general"]["url"], "x");
}

#[test]
fn commands_run_once_and_answer() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    tablet.beat();

    let worker = tablet.work_later(None);
    let done = server.ok(&["run", "lobby", "toast", "message=Hello=you"]);
    assert_eq!(done["state"], "success");
    assert_eq!(done["result"]["executed"], true);
    let ran = worker.join().unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0]["params"], json!({ "message": "Hello=you" }));
    assert!(tablet.work(None).is_empty());

    let worker = tablet.work_later(Some("not device owner"));
    let refused = server.err(5, &["run", "lobby", "reboot"]);
    assert_eq!(refused["details"]["error"], "not device owner");
    worker.join().unwrap();

    // The first outcome stands when the app reports twice.
    let id = done["id"].as_str().unwrap();
    let twice = json!({ "status": "error", "result": null, "error_message": "late" });
    let path = format!("commands/{id}/result/");
    assert_eq!(tablet.call("POST", &path, Some(twice.clone())).0, 200);
    let list = server.ok(&["commands", "lobby"]);
    let list = list["commands"].as_array().unwrap();
    assert_eq!(
        list.iter().find(|c| c["id"] == id).unwrap()["state"],
        "success"
    );

    // Another tablet cannot answer for this one, nor read its commands.
    let other = server.tablet("other");
    assert_eq!(other.call("POST", &path, Some(twice)).0, 404);
    assert_eq!(
        other
            .call("GET", &format!("devices/{}/commands/", tablet.id), None)
            .0,
        404
    );

    server.err(2, &["run", "lobby", "toast"]);
    server.err(2, &["run", "lobby", "explode"]);
    server.err(2, &["run", "lobby", "reload", "x=y"]);
    server.err(3, &["run", "nowhere", "reload"]);
}

#[test]
fn a_command_nobody_fetches_expires() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    let late = server.err(
        6,
        &["run", "lobby", "reload", "--ttl", "1", "--timeout", "10"],
    );
    assert_eq!(late["details"]["state"], "expired");
    assert_eq!(tablet.beat()["pending_commands"], 0);
    assert!(tablet.work(None).is_empty());
}

#[test]
fn passwords_are_not_shown_or_kept() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    let args = [
        "run",
        "lobby",
        "add_wifi_network",
        "ssid=guest",
        "password=wifi-secret",
        "--no-wait",
    ];
    assert_eq!(server.ok(&args)["params"]["password"], "(hidden)");
    tablet.beat();
    assert_eq!(tablet.work(None)[0]["params"]["password"], "wifi-secret");
    let pin = server.cli_with(&["config", "pin", "lobby", "--no-wait"], "975310", ADMIN);
    answer(pin);
    tablet.beat();
    tablet.beat();

    let shown = server.ok(&["device", "show", "lobby"]).to_string();
    assert!(!shown.contains("tablet-secret"));
    let server = server.restart();
    assert_eq!(
        server.ok(&["device", "list"])["devices"][0]["name"],
        "lobby"
    );
    // Fold the write-ahead log into the file, then look for what must be gone.
    let file = server.dir.join("kiosk.db");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let db = openseat_kiosk::open(&file).await.unwrap();
        sqlx::raw_sql("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&db)
            .await
            .unwrap();
        db.close().await;
    });
    let bytes = std::fs::read(&file).unwrap();
    let holds = |text: &str| bytes.windows(text.len()).any(|w| w == text.as_bytes());
    assert!(holds("lobby"));
    for secret in [
        "wifi-secret",
        "tablet-secret",
        "\"975310\"",
        tablet.key.as_str(),
        ADMIN,
    ] {
        assert!(!holds(secret), "{secret} is in the database");
    }
}

#[test]
fn a_screenshot_is_saved() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    tablet.beat();
    assert_eq!(tablet.upload(b"<html>"), 422);
    let worker = tablet.work_later(None);
    let file = server.dir.join("shot.png");
    server.ok(&["screenshot", "lobby", "--output", file.to_str().unwrap()]);
    worker.join().unwrap();
    assert_eq!(std::fs::read(file).unwrap(), PNG);
}

#[test]
fn a_removed_tablet_is_told_to_leave() {
    let server = Server::start();
    let mut tablet = server.tablet("lobby");
    tablet.beat();
    server.ok(&["device", "rename", "lobby", "Front door"]);
    server.ok(&["device", "remove", "Front door"]);
    assert_eq!(server.ok(&["device", "list"])["devices"], json!([]));
    // Told again when the first answer is lost.
    for _ in 0..2 {
        assert_eq!(tablet.beat()["force_unenroll"], true);
    }
    assert_eq!(
        tablet
            .call("GET", &format!("devices/{}/commands/", tablet.id), None)
            .0,
        404
    );

    // A tablet that leaves of its own accord is gone at once.
    let tablet = server.tablet("second");
    assert_eq!(
        tablet
            .call("POST", &format!("devices/{}/unenroll/", tablet.id), None)
            .0,
        200
    );
    assert_eq!(server.ok(&["device", "list"])["devices"], json!([]));
}

#[test]
fn a_tablet_never_gets_the_statuses_that_make_it_erase_itself() {
    let server = Server::start();
    let tablet = server.tablet("lobby");
    let url = format!("{}/api/v1/devices/{}/heartbeat/", server.url, tablet.id);
    for key in [None, Some("okd_wrong"), Some(ADMIN)] {
        let (status, _) = call("POST", &url, key, Some(json!({})));
        assert!(status != 401 && status != 403, "{status}");
        assert!(status >= 400);
    }
}

#[test]
fn only_the_admin_token_opens_the_admin_paths() {
    let server = Server::start();
    let tablet = server.tablet("lobby");
    for path in [
        "devices",
        "tokens",
        "commands/x",
        "nothing",
        "devices/x/screenshot",
    ] {
        let url = format!("{}/api/admin/v1/{path}", server.url);
        for key in [None, Some("wrong"), Some(tablet.key.as_str())] {
            assert_eq!(call("GET", &url, key, None).0, 401, "{path}");
        }
    }
    let output = server.cli_with(&["device", "list"], "", "wrong");
    assert_eq!(error(output, 4)["code"], "unauthorized");
    let gone = ["--server", "http://127.0.0.1:1", "device", "list"];
    assert_eq!(server.err(7, &gone)["code"], "unreachable");
}

#[test]
fn a_short_admin_token_is_refused() {
    let output = Command::new(env!("CARGO_BIN_EXE_openseat-kiosk-server"))
        .env("KIOSK_ADMIN_TOKEN", "short")
        .output()
        .unwrap();
    assert!(!output.status.success());
}

/// As a Hub starts it: a socket, a data directory, and `GET /`.
#[test]
fn it_runs_as_a_hub_runs_it() {
    let dir = new_dir();
    let socket = dir.join("app.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_openseat-kiosk-server"))
        .env("OPENSEAT_SOCKET", &socket)
        .env("OPENSEAT_DATA_DIR", &dir)
        .env("KIOSK_ADMIN_TOKEN", ADMIN)
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let mut stream = loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => break stream,
            Err(_) if start.elapsed() < Duration::from_secs(10) => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(e) => panic!("{e}"),
        }
    };
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: kiosk\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut text = String::new();
    stream.read_to_string(&mut text).unwrap();
    assert!(text.starts_with("HTTP/1.1 200"), "{text}");
    assert!(dir.join("kiosk.db").exists());
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_guide_names_every_command() {
    let guide = include_str!("../docs/agent-guide.md");
    for command in openseat_kiosk::catalog::COMMANDS {
        assert!(
            guide.contains(&format!("`{}`", command.name)),
            "{}",
            command.name
        );
    }
}
