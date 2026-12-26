//! The CLI: how an agent, or a person, works with the tablets.
//!
//! Answers are JSON on standard output, errors JSON on standard error, and
//! the exit code says what kind of error it was. `guide` explains the rest.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

use clap::{Args, Parser, Subcommand};
use serde_json::{Map, Value, json};

const GUIDE: &str = include_str!("../../docs/agent-guide.md");
const POLL: Duration = Duration::from_secs(2);

/// Manage FreeKiosk tablets through an OpenSeat Kiosk server.
///
/// Set KIOSK_SERVER to the server's address and KIOSK_ADMIN_TOKEN to its
/// admin token. Answers are JSON. Agents: read `openseat-kiosk guide` first.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// The server's address, as the tablets reach it.
    #[arg(long, env = "KIOSK_SERVER", global = true)]
    server: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print the guide for agents.
    Guide,
    /// Look at the tablets, rename or remove them.
    #[command(subcommand)]
    Device(DeviceCommand),
    /// Make and revoke the tokens that enroll tablets.
    #[command(subcommand)]
    Token(TokenCommand),
    /// Read and change a tablet's settings.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Have a tablet do something, and wait for its answer.
    Run(Run),
    /// List a tablet's last 50 commands.
    Commands { device: String },
    /// Take a screenshot and save it as a PNG file.
    Screenshot {
        device: String,
        /// Where to save it.
        #[arg(long, short)]
        output: PathBuf,
        #[command(flatten)]
        wait: Wait,
    },
}

#[derive(Subcommand)]
enum DeviceCommand {
    List,
    /// Show everything known of one tablet.
    Show {
        device: String,
    },
    Rename {
        device: String,
        name: String,
    },
    /// Remove a tablet. It loses its settings and leaves the server.
    Remove {
        device: String,
    },
}

#[derive(Subcommand)]
enum TokenCommand {
    /// Make a token that enrolls one tablet, once, within 24 hours.
    ///
    /// Enrolling resets the tablet. Without --pin-stdin its settings PIN is then 1234.
    Create {
        /// The tablet's name on the server.
        #[arg(long)]
        name: Option<String>,
        /// The page the tablet shows.
        #[arg(long)]
        url: Option<String>,
        /// Another setting, such as security.kioskEnabled=true. Repeatable.
        #[arg(long = "set", value_name = "PATH=VALUE")]
        set: Vec<String>,
        /// Read the tablet's settings PIN from standard input.
        #[arg(long)]
        pin_stdin: bool,
        /// Also draw the QR code to scan, on standard error.
        #[arg(long)]
        qr: bool,
    },
    /// List the tokens that are still open.
    List,
    Revoke {
        id: String,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Show the settings the tablet runs with, or the part at PATH.
    Get {
        device: String,
        path: Option<String>,
    },
    /// Change settings, such as general.url=https://example.com
    Set {
        device: String,
        #[arg(required = true, value_name = "PATH=VALUE")]
        set: Vec<String>,
        /// Send settings the tablet did not report.
        #[arg(long)]
        force: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// Set the PIN of the tablet's settings, read from standard input.
    Pin {
        device: String,
        #[command(flatten)]
        wait: Wait,
    },
}

#[derive(Args)]
struct Run {
    device: String,
    /// Such as reload, screen_off or toast. `guide` lists them all.
    r#type: String,
    /// A parameter, such as message=Hello. Repeatable.
    #[arg(value_name = "NAME=TEXT")]
    params: Vec<String>,
    /// Drop the command if the tablet does not fetch it within this many seconds.
    #[arg(long)]
    ttl: Option<i64>,
    #[command(flatten)]
    wait: Wait,
}

#[derive(Args)]
struct Wait {
    /// Return at once instead of waiting for the tablet.
    #[arg(long)]
    no_wait: bool,
    /// How many seconds to wait for the tablet.
    #[arg(long, default_value_t = 90)]
    timeout: u64,
}

/// What went wrong. The number is the program's exit code.
#[derive(Clone, Copy)]
enum Kind {
    Failed = 1,
    Usage = 2,
    NotFound = 3,
    Unauthorized = 4,
    Tablet = 5,
    Timeout = 6,
    Unreachable = 7,
}

struct Failure {
    kind: Kind,
    message: String,
    details: Value,
}

type Outcome<T> = Result<T, Failure>;

fn fail(kind: Kind, message: impl Into<String>) -> Failure {
    Failure {
        kind,
        message: message.into(),
        details: Value::Null,
    }
}

impl Failure {
    fn with(mut self, details: Value) -> Self {
        self.details = details;
        self
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let code = match failure.kind {
                Kind::Failed => "failed",
                Kind::Usage => "usage",
                Kind::NotFound => "not_found",
                Kind::Unauthorized => "unauthorized",
                Kind::Tablet => "tablet_error",
                Kind::Timeout => "timeout",
                Kind::Unreachable => "unreachable",
            };
            let mut error = json!({ "error": failure.message, "code": code });
            if !failure.details.is_null() {
                error["details"] = failure.details;
            }
            eprintln!("{error:#}");
            ExitCode::from(failure.kind as u8)
        }
    }
}

fn run(cli: Cli) -> Outcome<()> {
    if matches!(cli.command, Command::Guide) {
        return print(GUIDE);
    }
    let api = Api::new(cli.server)?;
    let answer = match cli.command {
        Command::Guide => return Ok(()),
        Command::Device(command) => match command {
            DeviceCommand::List => api.get("/devices")?,
            DeviceCommand::Show { device } => {
                api.get(&format!("/devices/{}", api.find(&device)?))?
            }
            DeviceCommand::Rename { device, name } => {
                let path = format!("/devices/{}", api.find(&device)?);
                api.send("PATCH", &path, &json!({ "name": name }))?
            }
            DeviceCommand::Remove { device } => {
                api.delete(&format!("/devices/{}", api.find(&device)?))?
            }
        },
        Command::Token(command) => match command {
            TokenCommand::Create {
                name,
                url,
                set,
                pin_stdin,
                qr,
            } => create_token(&api, name, url, &set, pin_stdin, qr)?,
            TokenCommand::List => api.get("/tokens")?,
            TokenCommand::Revoke { id } => api.delete(&format!("/tokens/{}", segment(&id)?))?,
        },
        Command::Config(command) => match command {
            ConfigCommand::Get { device, path } => {
                let answer = api.get(&format!("/devices/{}/config", api.find(&device)?))?;
                match path {
                    None => answer,
                    Some(path) => {
                        let pointer = format!("/config/{}", path.replace('.', "/"));
                        answer.pointer(&pointer).cloned().ok_or_else(|| {
                            fail(
                                Kind::NotFound,
                                format!("the tablet reported no setting \"{path}\""),
                            )
                        })?
                    }
                }
            }
            ConfigCommand::Set {
                device,
                set,
                force,
                wait,
            } => {
                let body = json!({ "config": settings(&set)?, "force": force });
                change_config(&api, &device, &body, &wait)?
            }
            ConfigCommand::Pin { device, wait } => {
                let body = json!({ "secrets": { "pin": read_pin()? } });
                change_config(&api, &device, &body, &wait)?
            }
        },
        Command::Run(run) => {
            let device = api.find(&run.device)?;
            let mut params = Map::new();
            for pair in &run.params {
                let (key, value) = split(pair)?;
                params.insert(key.into(), value.into());
            }
            command(&api, &device, &run.r#type, params, run.ttl, &run.wait)?
        }
        Command::Commands { device } => {
            api.get(&format!("/devices/{}/commands", api.find(&device)?))?
        }
        Command::Screenshot {
            device,
            output,
            wait,
        } => {
            if wait.no_wait {
                return Err(fail(
                    Kind::Usage,
                    "a screenshot always waits for the tablet",
                ));
            }
            let device = api.find(&device)?;
            let done = command(&api, &device, "screenshot", Map::new(), None, &wait)?;
            let id = done["id"].as_str().unwrap_or_default();
            let image = api.bytes(&format!("/devices/{device}/screenshot?after_command={id}"))?;
            std::fs::write(&output, &image).map_err(|e| {
                fail(
                    Kind::Failed,
                    format!("cannot write {}: {e}", output.display()),
                )
            })?;
            json!({ "device_id": device, "file": output, "bytes": image.len() })
        }
    };
    print(&format!("{answer:#}\n"))
}

/// Writes to standard output. A reader that stops early is not an error.
fn print(text: &str) -> Outcome<()> {
    match std::io::stdout().write_all(text.as_bytes()) {
        Err(e) if e.kind() != std::io::ErrorKind::BrokenPipe => {
            Err(fail(Kind::Failed, format!("cannot write the answer: {e}")))
        }
        _ => Ok(()),
    }
}

fn create_token(
    api: &Api,
    name: Option<String>,
    url: Option<String>,
    set: &[String],
    pin_stdin: bool,
    qr: bool,
) -> Outcome<Value> {
    let mut config = settings(set)?;
    if let Some(url) = url {
        let change = json!({ "general": { "url": url } });
        if let Value::Object(change) = change {
            openseat_kiosk::settings::merge(&mut config, change);
        }
    }
    let mut body = json!({ "name": name, "config": config });
    if pin_stdin {
        body["secrets"] = json!({ "pin": read_pin()? });
    }
    let mut answer = api.send("POST", "/tokens", &body)?;
    let token = answer["token"].as_str().unwrap_or_default().to_owned();
    // What the app's scanner reads: the address and the token.
    let code = json!({ "url": api.server, "token": token }).to_string();
    answer["server"] = api.server.clone().into();
    // The app takes this only with its present PIN, which is not known here.
    answer["adb"] = format!(
        "adb shell am start -n com.freekiosk/.MainActivity --es pin PIN --es cloud_url {} --es cloud_token {token}",
        api.server
    )
    .into();
    answer["qr_text"] = code.clone().into();
    if !pin_stdin {
        answer["warning"] =
            "no PIN given: once enrolled, the tablet's settings open with the PIN 1234".into();
    }
    if qr {
        let image = qrcode::QrCode::new(&code)
            .map_err(|e| fail(Kind::Failed, format!("cannot draw the QR code: {e}")))?
            .render::<qrcode::render::unicode::Dense1x2>()
            // A terminal is usually dark: draw the light parts.
            .dark_color(qrcode::render::unicode::Dense1x2::Light)
            .light_color(qrcode::render::unicode::Dense1x2::Dark)
            .build();
        eprintln!("{image}");
    }
    Ok(answer)
}

fn change_config(api: &Api, device: &str, body: &Value, wait: &Wait) -> Outcome<Value> {
    let device = api.find(device)?;
    let path = format!("/devices/{device}/config");
    let mut answer = api.send("PATCH", &path, body)?;
    let version = answer["config_version"].as_i64().unwrap_or_default();
    if wait.no_wait {
        return Ok(answer);
    }
    let start = Instant::now();
    loop {
        let state = api.get(&path)?;
        if state["config_version_on_tablet"].as_i64() >= Some(version) {
            answer["config_pending"] = false.into();
            return Ok(answer);
        }
        if start.elapsed() >= Duration::from_secs(wait.timeout) {
            return Err(fail(
                Kind::Timeout,
                "the tablet has not confirmed the change yet; it will get it when it next reports",
            )
            .with(answer));
        }
        sleep(POLL);
    }
}

fn command(
    api: &Api,
    device: &str,
    kind: &str,
    params: Map<String, Value>,
    ttl: Option<i64>,
    wait: &Wait,
) -> Outcome<Value> {
    let body = json!({ "type": kind, "params": params, "ttl_seconds": ttl });
    let mut state = api.send("POST", &format!("/devices/{device}/commands"), &body)?;
    if wait.no_wait {
        return Ok(state);
    }
    let path = format!("/commands/{}", state["id"].as_str().unwrap_or_default());
    let start = Instant::now();
    loop {
        match state["state"].as_str() {
            Some("success") => return Ok(state),
            Some("error") => {
                let why = state["error"].as_str().unwrap_or("no reason given");
                return Err(fail(Kind::Tablet, format!("the tablet refused: {why}")).with(state));
            }
            Some("expired") => {
                return Err(fail(
                    Kind::Timeout,
                    "the tablet did not fetch the command in time",
                )
                .with(state));
            }
            _ => {}
        }
        if start.elapsed() >= Duration::from_secs(wait.timeout) {
            let message = if state["state"] == "sent" {
                "the tablet took the command but has not answered yet"
            } else {
                "the tablet has not fetched the command yet; it still will, until it expires"
            };
            return Err(fail(Kind::Timeout, message).with(state));
        }
        sleep(POLL);
        state = api.get(&path)?;
    }
}

fn split(pair: &str) -> Outcome<(&str, &str)> {
    pair.split_once('=')
        .filter(|(key, _)| !key.is_empty())
        .ok_or_else(|| fail(Kind::Usage, format!("\"{pair}\" is not NAME=VALUE")))
}

/// Builds a settings object from `a.b.c=value`. A value that is JSON is
/// taken as JSON, anything else as text.
fn settings(pairs: &[String]) -> Outcome<Map<String, Value>> {
    let mut all = Map::new();
    for pair in pairs {
        let (path, text) = split(pair)?;
        let value = serde_json::from_str(text).unwrap_or_else(|_| Value::from(text));
        let change = path
            .rsplit('.')
            .fold(value, |inner, key| json!({ key: inner }));
        if let Value::Object(change) = change {
            openseat_kiosk::settings::merge(&mut all, change);
        }
    }
    Ok(all)
}

fn read_pin() -> Outcome<String> {
    let mut text = String::new();
    std::io::stdin()
        .take(100)
        .read_to_string(&mut text)
        .map_err(|e| fail(Kind::Usage, format!("cannot read the PIN: {e}")))?;
    Ok(text.trim().to_owned())
}

/// An id as one piece of a path.
fn segment(id: &str) -> Outcome<&str> {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    if !id.is_empty() && id.bytes().all(plain) {
        return Ok(id);
    }
    Err(fail(Kind::Usage, format!("\"{id}\" is not an id")))
}

struct Api {
    server: String,
    token: String,
    agent: ureq::Agent,
}

impl Api {
    fn new(server: Option<String>) -> Outcome<Self> {
        let server = server.ok_or_else(|| {
            fail(
                Kind::Usage,
                "set KIOSK_SERVER or --server to the server's address",
            )
        })?;
        let server = server.trim_end_matches('/').to_owned();
        if !server.starts_with("https://") && !server.starts_with("http://") {
            return Err(fail(
                Kind::Usage,
                "the server's address must begin with https:// or http://",
            ));
        }
        let token = std::env::var("KIOSK_ADMIN_TOKEN")
            .ok()
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                fail(
                    Kind::Usage,
                    "set KIOSK_ADMIN_TOKEN to the server's admin token",
                )
            })?;
        // `ring`, as in the Hub: the newer default needs CMake to build. It is
        // marked deprecated only for its lack of post-quantum key exchange.
        // An error means that a provider is there already.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let tls = ureq::tls::TlsConfig::builder()
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(30)))
            .build()
            .into();
        Ok(Self {
            server,
            token,
            agent,
        })
    }

    fn get(&self, path: &str) -> Outcome<Value> {
        parse(&self.bytes(path)?)
    }

    fn bytes(&self, path: &str) -> Outcome<Vec<u8>> {
        let request = self.agent.get(self.address(path));
        read(request.header("Authorization", self.bearer()).call())
    }

    fn delete(&self, path: &str) -> Outcome<Value> {
        let request = self.agent.delete(self.address(path));
        parse(&read(
            request.header("Authorization", self.bearer()).call(),
        )?)
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> Outcome<Value> {
        let request = match method {
            "PATCH" => self.agent.patch(self.address(path)),
            _ => self.agent.post(self.address(path)),
        };
        parse(&read(
            request
                .header("Authorization", self.bearer())
                .send_json(body),
        )?)
    }

    fn address(&self, path: &str) -> String {
        format!("{}/api/admin/v1{path}", self.server)
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token)
    }

    /// The id of the tablet with this id or name.
    fn find(&self, wanted: &str) -> Outcome<String> {
        let list = self.get("/devices")?;
        let devices = list["devices"].as_array().cloned().unwrap_or_default();
        let ids = |key: &str| -> Vec<String> {
            devices
                .iter()
                .filter(|d| d[key] == wanted)
                .filter_map(|d| d["id"].as_str().map(str::to_owned))
                .collect()
        };
        let mut found = ids("id");
        if found.is_empty() {
            found = ids("name");
        }
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(fail(Kind::NotFound, format!("no tablet \"{wanted}\""))),
            _ => Err(fail(
                Kind::Usage,
                format!("several tablets are named \"{wanted}\"; use an id"),
            )
            .with(json!(found))),
        }
    }
}

fn read(answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Outcome<Vec<u8>> {
    let unreachable =
        |e: ureq::Error| fail(Kind::Unreachable, format!("cannot reach the server: {e}"));
    let mut answer = answer.map_err(unreachable)?;
    let status = answer.status().as_u16();
    let body = answer
        .body_mut()
        .with_config()
        .limit(20 * 1024 * 1024)
        .read_to_vec()
        .map_err(unreachable)?;
    if (200..300).contains(&status) {
        return Ok(body);
    }
    let kind = match status {
        401 | 403 => Kind::Unauthorized,
        404 => Kind::NotFound,
        400 | 422 => Kind::Usage,
        502..=504 => Kind::Unreachable,
        _ => Kind::Failed,
    };
    let ours = serde_json::from_slice::<Value>(&body).ok();
    let message = ours
        .as_ref()
        .and_then(|b| b["error"].as_str().map(str::to_owned))
        .unwrap_or_else(|| format!("the server answered with status {status}"));
    Err(fail(kind, message))
}

fn parse(body: &[u8]) -> Outcome<Value> {
    serde_json::from_slice(body).map_err(|_| {
        fail(
            Kind::Failed,
            "the answer is not JSON; is this an OpenSeat Kiosk server?",
        )
    })
}
