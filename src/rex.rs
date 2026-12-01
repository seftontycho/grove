use anyhow::{Context, Result, bail};
use serde::{Deserialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::multiplexer::{
    Multiplexer, Session, SessionName, TemplateContext, load_template, render_template,
};

const DEFAULT_LAYOUT: &str = include_str!("../templates/rex.json");

/// Rex apps refuse navigation briefly after a keypress (e.g. the Enter that
/// launched grove from a Rex terminal) or while another navigation runs.
/// These refusals are transient, so `session.select` is retried for a while.
const TRANSIENT_REFUSALS: &[&str] = &[
    "person is typing",
    "Another navigation is still in progress",
];
const SELECT_RETRY_DELAY: Duration = Duration::from_millis(250);
const SELECT_RETRY_WINDOW: Duration = Duration::from_secs(5);

/// Rex owns the terminals; "attach" selects a session in a connected native app.
pub struct RexBackend {
    binary: PathBuf,
    endpoint: String,
    client: Option<String>,
}

#[derive(Deserialize)]
struct Identity {
    endpoint: String,
}

#[derive(Deserialize)]
struct Sessions {
    sessions: Vec<RexSession>,
}

#[derive(Deserialize)]
struct RexSession {
    session_id: String,
    label: Option<String>,
}

#[derive(Deserialize)]
struct Clients {
    clients: Vec<Client>,
}

#[derive(Deserialize)]
struct Client {
    client_id: String,
    info: Option<ClientInfo>,
    connection_state: Option<String>,
}

#[derive(Deserialize)]
struct ClientInfo {
    kind: String,
    label: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Tab {
    name: String,
    command: Vec<String>,
}

#[derive(Deserialize)]
struct Created {
    session_id: String,
}

impl RexBackend {
    pub fn new(binary: Option<&Path>, client: Option<&str>) -> Result<Self> {
        let binary = find_binary(binary)?;
        let identity: Identity =
            json(Command::new(&binary).args(["--autostart=false", "whoami", "--json"]))?;
        // Grove resolves Git worktrees on this machine. Never send those paths
        // to a remote Rex server (where a missing cwd can fall back to HOME).
        if !identity.endpoint.starts_with("unix://") {
            bail!(
                "Grove's Rex backend requires a local Unix-socket server; \
                 connected to {}. Run Grove on the machine hosting the worktrees.",
                identity.endpoint
            );
        }
        Ok(Self {
            binary,
            endpoint: identity.endpoint,
            client: client
                .map(str::to_owned)
                .or_else(|| std::env::var("REX_CLIENT").ok()),
        })
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.binary);
        command.args(["-S", &self.endpoint, "--autostart=false"]);
        command
    }

    fn sessions(&self) -> Result<Vec<RexSession>> {
        let result: Sessions = json(self.command().args(["ls", "--json"]))?;
        Ok(result.sessions)
    }

    fn find_session(&self, name: &str) -> Result<Option<RexSession>> {
        let mut matches = self
            .sessions()?
            .into_iter()
            .filter(|s| s.label.as_deref() == Some(name) || s.session_id == name);
        let session = matches.next();
        if matches.next().is_some() {
            bail!(
                "Multiple Rex sessions match '{name}'; rename duplicates in Rex before continuing."
            );
        }
        Ok(session)
    }

    fn client_id(&self) -> Result<String> {
        let result: Clients = json(self.command().args(["client", "ls", "--json"]))?;
        let mut apps = result.clients.into_iter().filter(|c| {
            c.info.as_ref().is_some_and(|i| i.kind == "app")
                && c.connection_state.as_deref().unwrap_or("connected") == "connected"
                && self.client.as_ref().is_none_or(|target| {
                    c.client_id == *target
                        || c.info.as_ref().and_then(|i| i.label.as_ref()) == Some(target)
                })
        });
        let client = apps.next().context(
            "No matching Rex app is connected. Open Rex, or update rex_client in Grove's config.",
        )?;
        if apps.next().is_some() {
            bail!(
                "Several Rex apps are connected. Set rex_client to the intended app's label or ID \
                 in Grove's config (see `rex client ls`)."
            );
        }
        Ok(client.client_id)
    }

    fn select(&self, client_id: &str, session_id: &str) -> Result<()> {
        let args = serde_json::json!({ "session_id": session_id }).to_string();
        let deadline = Instant::now() + SELECT_RETRY_WINDOW;
        loop {
            let result = run(self.command().args([
                "-C",
                client_id,
                "do",
                "session.select",
                "--args",
                &args,
                "--json",
            ]));
            let error = match result {
                Ok(_) => return Ok(()),
                Err(error) => error,
            };
            let message = error.to_string();
            if TRANSIENT_REFUSALS.iter().any(|r| message.contains(r)) {
                if Instant::now() < deadline {
                    std::thread::sleep(SELECT_RETRY_DELAY);
                    continue;
                }
                return Err(
                    error.context("Rex kept refusing to show the session; switch to it in Rex")
                );
            }
            // A refusal names its reason; anything else is likely Remote Control being off.
            let hint = if message.contains("nothing was done") {
                "Rex refused to show the session"
            } else {
                "Could not show the session in Rex; enable Remote Control in Rex's settings"
            };
            return Err(error.context(hint));
        }
    }

    fn layout(&self, name: &SessionName, cwd: &Path, shell: &str) -> Result<Vec<Tab>> {
        let label = self.session_name(name);
        let template = load_template("rex.json", DEFAULT_LAYOUT)?;
        let context = TemplateContext {
            worktree_path: &cwd.to_string_lossy(),
            shell,
            session_name: &label,
            repo: &name.repo,
            branch: &name.branch,
        };
        let rendered = render_template(&template, &context)?;
        let tabs: Vec<Tab> = serde_json::from_str(&rendered)
            .context("Invalid Grove Rex layout (templates/rex.json)")?;
        if tabs.is_empty()
            || tabs.iter().any(|t| {
                t.name.trim().is_empty() || t.command.is_empty() || t.command[0].trim().is_empty()
            })
        {
            bail!("Rex layout must contain named tabs, each with a nonempty command argv array.");
        }
        Ok(tabs)
    }
}

impl Multiplexer for RexBackend {
    fn session_name(&self, name: &SessionName) -> String {
        name.to_string()
    }

    fn create_session(&self, name: &SessionName, worktree_path: &Path, shell: &str) -> Result<()> {
        let label = self.session_name(name);
        if let Some(existing) = self.find_session(&label)? {
            let client = self.client_id()?;
            return self.select(&client, &existing.session_id);
        }
        let client = self.client_id()?;
        let cwd = worktree_path
            .canonicalize()
            .context("Rex worktree directory does not exist")?;
        if !cwd.is_dir() {
            bail!("Rex worktree path is not a directory: {}", cwd.display());
        }
        let tabs = self.layout(name, &cwd, shell)?;
        let first = &tabs[0];
        let created: Created = json(
            self.command()
                .args(["new", &label, "--cwd"])
                .arg(&cwd)
                .args(["--window", &first.name, "--shell", shell, "--json", "--"])
                .args(&first.command),
        )
        .context("Could not create Rex session; check `rex ls` before retrying")?;

        // Subsequent commands always use the returned ID, never a mutable label
        // or the caller's current REX_SESSION. Keep the shell tab selected.
        for tab in tabs.iter().skip(1) {
            run(self
                .command()
                .args([
                    "window",
                    "new",
                    "-s",
                    &created.session_id,
                    &tab.name,
                    "--cwd",
                ])
                .arg(&cwd)
                .args(["--shell", shell, "--focus=false", "--json", "--"])
                .args(&tab.command))
            .with_context(|| {
                format!(
                    "Rex session '{}' ({}) was created, but tab '{}' could not be created. \
                     The partial session was preserved; inspect it before retrying.",
                    label, created.session_id, tab.name
                )
            })?;
        }
        self.select(&client, &created.session_id)
            .with_context(|| format!("Session '{label}' was created and is still running"))?;
        Ok(())
    }

    fn list_sessions(&self) -> Result<Vec<Session>> {
        Ok(self
            .sessions()?
            .into_iter()
            .map(|s| Session {
                name: s.label.filter(|l| !l.is_empty()).unwrap_or(s.session_id),
            })
            .collect())
    }

    fn attach_session(&self, name: &str) -> Result<()> {
        let session = self
            .find_session(name)?
            .with_context(|| format!("No Rex session named '{name}'"))?;
        self.select(&self.client_id()?, &session.session_id)
    }

    fn kill_session(&self, name: &str) -> Result<()> {
        if let Some(session) = self.find_session(name)? {
            run(self.command().args(["kill", &session.session_id]))?;
        }
        Ok(())
    }
}

fn find_binary(configured: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = configured {
        if !path.is_file() {
            bail!("Configured rex_binary does not exist: {}", path.display());
        }
        return Ok(path.to_path_buf());
    }
    let bundled = std::env::var_os("REX_BIN_DIR").map(|p| PathBuf::from(p).join("rex"));
    let path = std::env::var_os("PATH").into_iter().flat_map(|paths| {
        std::env::split_paths(&paths)
            .map(|p| p.join("rex"))
            .collect::<Vec<_>>()
    });
    bundled
        .into_iter()
        .chain(path)
        .find(|p| p.is_file())
        .context("Rex CLI not found. Set rex_binary in Grove's config, or put Rex on PATH.")
}

fn run(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.output().context("Failed to run Rex CLI")?;
    if !output.status.success() {
        bail!(
            "Rex command failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

fn json<T: DeserializeOwned>(command: &mut Command) -> Result<T> {
    serde_json::from_slice(&run(command)?).context("Rex CLI returned an unexpected JSON response")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct FakeRex {
        _dir: tempfile::TempDir,
        binary: PathBuf,
        log: PathBuf,
    }

    impl FakeRex {
        fn new(sessions: &str, clients: &str, endpoint: &str, fail_editor: bool) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let binary = dir.path().join("rex");
            let log = dir.path().join("calls");
            let script = format!(
                r#"#!/bin/sh
printf '%s\000' "$@" >> '{log}'
printf '\n' >> '{log}'
case " $* " in
  *" whoami "*) printf '%s\n' '{{"endpoint":"{endpoint}"}}' ;;
  *" client ls "*) printf '%s\n' '{clients}' ;;
  *" ls "*) printf '%s\n' '{sessions}' ;;
  *" window new "*)
    if [ "{fail}" = "true" ]; then echo 'tab failed' >&2; exit 1; fi
    printf '%s\n' '{{"window_id":"window:new","block_ids":["block:new"]}}' ;;
  *" new "*) printf '%s\n' '{{"session_id":"session:created","initial_windows":[]}}' ;;
  *" do session.select "*)
    if [ -s '{errors}' ]; then
      head -n 1 '{errors}' >&2; sed -i 1d '{errors}'; exit 1
    fi
    printf '%s\n' 'null' ;;
  *" kill "*) ;;
  *) echo 'unexpected command' >&2; exit 2 ;;
esac
"#,
                log = log.display(),
                errors = dir.path().join("select_errors").display(),
                fail = fail_editor,
            );
            std::fs::write(&binary, script).unwrap();
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
            Self {
                _dir: dir,
                binary,
                log,
            }
        }

        fn backend(&self) -> RexBackend {
            // A script written just now can be briefly "busy" (ETXTBSY) while another
            // test thread's fork still holds its write descriptor; retry the first run.
            for _ in 0..100 {
                match RexBackend::new(Some(&self.binary), Some("app:test")) {
                    Err(e)
                        if e.chain().any(|c| {
                            c.downcast_ref::<std::io::Error>()
                                .is_some_and(|io| io.raw_os_error() == Some(26))
                        }) =>
                    {
                        std::thread::sleep(Duration::from_millis(10))
                    }
                    result => return result.unwrap(),
                }
            }
            panic!("fake rex stayed busy");
        }

        /// Make the next `session.select` calls fail, one stderr line each.
        fn fail_selects(&self, errors: &[&str]) {
            let mut text = errors.join("\n");
            text.push('\n');
            std::fs::write(self._dir.path().join("select_errors"), text).unwrap();
        }

        fn selects(&self) -> usize {
            self.calls()
                .iter()
                .filter(|a| a.contains(&"session.select".into()))
                .count()
        }

        fn calls(&self) -> Vec<Vec<String>> {
            std::fs::read_to_string(&self.log)
                .unwrap()
                .lines()
                .map(|l| {
                    l.split('\0')
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect()
                })
                .collect()
        }
    }

    const APP: &str = r#"{"clients":[{"client_id":"app:test","info":{"kind":"app","label":"mac"},"connection_state":"connected"}]}"#;
    const EMPTY: &str = r#"{"sessions":[]}"#;
    const EXISTING: &str =
        r#"{"sessions":[{"session_id":"session:existing","label":"repo/feat/auth"}]}"#;

    #[test]
    fn creates_three_tabs_with_cwd_argv_and_full_session_id() {
        let fake = FakeRex::new(EMPTY, APP, "unix:///test.sock", false);
        let cwd = fake._dir.path().join("checkout with spaces");
        std::fs::create_dir(&cwd).unwrap();
        let backend = fake.backend();
        backend
            .create_session(&SessionName::new("repo", "feat/auth"), &cwd, "fish")
            .unwrap();
        let calls = fake.calls();
        let new = calls
            .iter()
            .find(|a| a.contains(&"new".into()) && !a.contains(&"window".into()))
            .unwrap();
        assert!(new.windows(2).any(|a| a == ["new", "repo/feat/auth"]));
        assert!(
            new.windows(2)
                .any(|a| a[0] == "--cwd" && Path::new(&a[1]) == cwd.canonicalize().unwrap())
        );
        assert!(new.ends_with(&["--".into(), "fish".into(), "--login".into()]));
        let tabs: Vec<_> = calls
            .iter()
            .filter(|a| a.contains(&"window".into()))
            .collect();
        assert_eq!(tabs.len(), 2);
        assert!(
            tabs.iter()
                .all(|a| a.windows(2).any(|p| p == ["-s", "session:created"]))
        );
        assert!(tabs.iter().all(|a| a.contains(&"--focus=false".into())));
        assert!(tabs[0].ends_with(&["--".into(), "nvim".into(), ".".into()]));
        assert!(tabs[1].ends_with(&["--".into(), "opencode".into()]));
        assert!(
            calls
                .last()
                .unwrap()
                .iter()
                .any(|a| a == r#"{"session_id":"session:created"}"#)
        );
        assert!(backend.is_repo_session("repo", "repo/feat/auth"));
        assert!(!backend.is_repo_session("rep", "repo/feat/auth"));
    }

    const TYPING: &str = "Error: The person is typing; try again after a pause; nothing was done.";

    fn open_existing(fake: &FakeRex) -> Result<()> {
        fake.backend().create_session(
            &SessionName::new("repo", "feat/auth"),
            Path::new("/unused"),
            "fish",
        )
    }

    #[test]
    fn select_retries_while_the_person_is_typing() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.fail_selects(&[TYPING, TYPING]);
        open_existing(&fake).unwrap();
        assert_eq!(fake.selects(), 3);
    }

    #[test]
    fn select_does_not_retry_other_refusals_or_blame_remote_control() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.fail_selects(&["Error: A dialog is open; nothing was done."]);
        let error = format!("{:#}", open_existing(&fake).unwrap_err());
        assert_eq!(fake.selects(), 1);
        assert!(error.contains("A dialog is open"), "{error}");
        assert!(!error.contains("Remote Control"), "{error}");
    }

    #[test]
    fn select_failure_without_refusal_suggests_remote_control() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.fail_selects(&["Error: remote control is disabled"]);
        let error = format!("{:#}", open_existing(&fake).unwrap_err());
        assert_eq!(fake.selects(), 1);
        assert!(error.contains("enable Remote Control"), "{error}");
    }

    #[test]
    fn opening_existing_session_selects_without_creating_tabs() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.backend()
            .create_session(
                &SessionName::new("repo", "feat/auth"),
                Path::new("/unused"),
                "fish",
            )
            .unwrap();
        let calls = fake.calls();
        assert!(!calls.iter().any(|a| a.contains(&"new".into())));
        assert!(
            calls
                .last()
                .unwrap()
                .iter()
                .any(|a| a.contains("session:existing"))
        );
    }

    #[test]
    fn duplicate_labels_refuse_attach_and_kill() {
        let sessions = r#"{"sessions":[{"session_id":"session:a","label":"repo/feat/auth"},{"session_id":"session:b","label":"repo/feat/auth"}]}"#;
        let fake = FakeRex::new(sessions, APP, "unix:///test.sock", false);
        let backend = fake.backend();
        assert!(backend.attach_session("repo/feat/auth").is_err());
        assert!(backend.kill_session("repo/feat/auth").is_err());
        assert!(
            !fake
                .calls()
                .iter()
                .any(|a| a.contains(&"kill".into()) || a.contains(&"do".into()))
        );
    }

    #[test]
    fn close_uses_exact_session_id_not_label() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.backend().kill_session("repo/feat/auth").unwrap();
        assert!(
            fake.calls()
                .last()
                .unwrap()
                .ends_with(&["kill".into(), "session:existing".into()])
        );
    }

    #[test]
    fn partial_creation_is_preserved_on_failure() {
        let fake = FakeRex::new(EMPTY, APP, "unix:///test.sock", true);
        let error = fake
            .backend()
            .create_session(&SessionName::new("repo", "main"), fake._dir.path(), "fish")
            .unwrap_err();
        assert!(error.to_string().contains("partial session was preserved"));
        assert!(!fake.calls().iter().any(|a| a.contains(&"kill".into())));
    }

    #[test]
    fn rejects_remote_server_before_any_mutation() {
        let fake = FakeRex::new(EMPTY, APP, "ssh://devbox", false);
        assert!(RexBackend::new(Some(&fake.binary), None).is_err());
        assert_eq!(fake.calls().len(), 1);
    }

    #[test]
    fn refuses_multiple_apps_instead_of_guessing() {
        let clients = r#"{"clients":[{"client_id":"app:a","info":{"kind":"app"}},{"client_id":"app:b","info":{"kind":"app"}}]}"#;
        let fake = FakeRex::new(EMPTY, clients, "unix:///test.sock", false);
        let mut backend = fake.backend();
        backend.client = None;
        assert!(
            backend
                .client_id()
                .unwrap_err()
                .to_string()
                .contains("Several Rex apps")
        );
    }

    #[test]
    fn session_list_keeps_labels_and_unnamed_ids() {
        let sessions = r#"{"sessions":[{"session_id":"session:a","label":"repo/main"},{"session_id":"session:b"}]}"#;
        let fake = FakeRex::new(sessions, APP, "unix:///test.sock", false);
        let sessions = fake.backend().list_sessions().unwrap();
        assert_eq!(sessions[0].name, "repo/main");
        assert_eq!(sessions[1].name, "session:b");
    }

    #[test]
    fn missing_app_refuses_creation_without_starting_programs() {
        let fake = FakeRex::new(EMPTY, r#"{"clients":[]}"#, "unix:///test.sock", false);
        let error = fake
            .backend()
            .create_session(&SessionName::new("repo", "main"), fake._dir.path(), "fish")
            .unwrap_err();
        assert!(error.to_string().contains("No matching Rex app"));
        assert!(!fake.calls().iter().any(|a| a.contains(&"new".into())));
    }

    #[test]
    fn closing_missing_session_does_not_kill_anything() {
        let fake = FakeRex::new(EMPTY, APP, "unix:///test.sock", false);
        fake.backend().kill_session("repo/missing").unwrap();
        assert!(!fake.calls().iter().any(|a| a.contains(&"kill".into())));
    }

    #[test]
    fn selecting_a_session_by_full_id_works() {
        let fake = FakeRex::new(EXISTING, APP, "unix:///test.sock", false);
        fake.backend().attach_session("session:existing").unwrap();
        assert!(
            fake.calls()
                .last()
                .unwrap()
                .iter()
                .any(|a| a == r#"{"session_id":"session:existing"}"#)
        );
    }
}
