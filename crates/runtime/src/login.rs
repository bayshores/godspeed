//! Signing the learner in to their agent from godspeed. Codex signs in to
//! godspeed's own settings folder through app-server; Claude Code runs its own
//! `claude auth login`, which writes its own login. godspeed never reads or copies a login.

use std::ffi::OsString;
use std::sync::Arc;

use gs_base::tasks;
use gs_core::spaces::agent_folder::FolderAgent;
use tokio::sync::oneshot;

use crate::claude::login as claude_login;
use crate::cli_login::{CliLogin, Ended};
use crate::codex::agent::{CodexLogin, Connection as CodexConnection};
use crate::process::{LeftRunning, antigravity_vars};
use crate::session::{Runtime, Trouble};

/// A sign-in under way.
pub struct Login {
	/// The page the learner signs in on.
	pub url: String,
	/// The agent opens the page itself. Opened once more, the learner gets two of them.
	pub opens_itself: bool,
	/// Claude Code's sign-in page may show a code for the learner to paste back.
	pub takes_code: bool,
	/// Ok once signed in; an error says why not (cancelled, failed, or timed out).
	pub ended: oneshot::Receiver<Result<(), String>>,
	pub control: LoginControl,
}

/// Sends the sign-in a code or cancels it. Dropping the last one ends Claude Code's.
#[derive(Clone)]
pub struct LoginControl(Arc<Control>);

enum Control {
	Codex { connection: Arc<CodexConnection>, id: String },
	Cli(CliLogin),
}

impl LoginControl {
	/// Gives Claude Code or Antigravity the code its sign-in page showed.
	pub async fn send_code(&self, code: &str) -> Result<(), String> {
		match &*self.0 {
			Control::Codex { .. } => Err("Codex's sign-in takes no code".to_owned()),
			Control::Cli(login) => login.send_code(code).await,
		}
	}

	/// Stops the sign-in; `ended` then says so.
	pub async fn cancel(&self) -> Result<(), String> {
		match &*self.0 {
			Control::Codex { connection, id } => connection.login_cancel(id).await,
			Control::Cli(login) => {
				login.cancel();
				Ok(())
			}
		}
	}
}

/// Names Antigravity's sign-in program in the log.
const AGY_LOGIN: &str = "agy login";

/// What a sign-in answers while the learner starts the agent with their own command, which
/// godspeed asks nothing of.
const OWN_COMMAND: &str = "godspeed starts this agent with your own command, so it doesn't sign it in.";

impl Runtime {
	/// Starts the learner's sign-in.
	pub async fn login(&self) -> Result<Login, String> {
		if self.own_command().is_some() {
			return Err(OWN_COMMAND.to_owned());
		}
		match self.agent() {
			FolderAgent::Codex => {
				let connection = self.codex_connection().await?;
				let CodexLogin { id, url, ended } = connection.login_start().await?;
				Ok(Login { url, opens_itself: false, takes_code: false, ended, control: LoginControl(Arc::new(Control::Codex { connection, id })) })
			}
			FolderAgent::Claude => {
				let env = self.env().ok_or("the stand-in agent has no sign-in")?;
				let (login, url, ended) = claude_login::start(env).await?;
				Ok(Login { url, opens_itself: true, takes_code: true, ended, control: LoginControl(Arc::new(Control::Cli(login))) })
			}
			FolderAgent::Antigravity => {
				let env = self.env().ok_or("the stand-in agent has no sign-in")?;
				let agy = env.find_agent(FolderAgent::Antigravity).await?;
				let mut launch = env.launch(agy).await?;
				launch.args.extend(["login", "--no-browser"].map(OsString::from));
				let vars = antigravity_vars(&env.vars().await);
				let (login, url, ended) = CliLogin::start(AGY_LOGIN, &launch, &vars, LeftRunning::Ends).await?;
				let ended = forgets_refusal(ended, self.trouble.clone());
				Ok(Login { url, opens_itself: false, takes_code: true, ended, control: LoginControl(Arc::new(Control::Cli(login))) })
			}
		}
	}
}

/// `ended`, passed on once a refusal from before a good sign-in is forgotten: whoever waits for it
/// checks the agent right then.
fn forgets_refusal(ended: Ended, trouble: Trouble) -> Ended {
	let (tx, passed_on) = oneshot::channel();
	tasks::detach(AGY_LOGIN, async move {
		// A sign-in dropped without an answer passes nothing on.
		let Ok(result) = ended.await else { return };
		if result.is_ok() {
			trouble.forget_refusal();
		}
		// Whoever asked may have stopped waiting.
		let _ = tx.send(result);
	});
	passed_on
}
