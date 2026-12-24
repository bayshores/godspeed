//! Signing Claude Code in from the setup card, on stand-in programs that print what the real
//! `claude`, `claude auth login` and `node` print: one sign-in at a time, a code reaching its
//! input, a finished sign-in checked again, a cancel, a failure, and the 5 minutes running out.
//! A failure stays when another agent's check passes.
//! One test, since it moves the app clock.
#![cfg(unix)]

mod agent_stand_ins;

use std::path::Path;

use gs_base::{clock, fsx};
use gs_json::Json;
use gs_runtime::Runtime;
use gs_services::app::agent_health::health_view;
use gs_services::app::agent_login::{LoginError, cancel_login, send_login_code, start_login};
use gs_services::app::agent_models::agent_model_list;

use agent_stand_ins::{MAX, alive, app, claude, codex, ended, env, folder, pick, program, view_when};

const LINK: &str = "https://claude.com/cai/oauth/authorize?code=true&client_id=c&state=s";

const SIGNED_OUT: &str = r#"{ "loggedIn": false, "authMethod": "none", "apiProvider": "firstParty", "loginExpiresAt": null }"#;

/// `claude`: its version, the account in `status`, and a sign-in that takes the code "good",
/// which signs it in. Each sign-in started adds a line to `starts` and keeps its PID in `pid`.
fn stand_ins(dir: &Path) {
	fsx::write_text_atomic(&dir.join("status"), SIGNED_OUT).unwrap();
	let login = format!(
		"echo started >> \"$dir/starts\"\necho $$ > \"$dir/pid\"\nprintf 'Opening browser to sign in…\\nIf the browser didn'\\''t open, visit:\\n{LINK}\\nPaste code here if prompted > '\nread -r code\n[ \"$code\" = good ] || exit 1\ncp \"$dir/max\" \"$dir/status\"\necho 'Login successful.'\n"
	);
	program(dir, "claude", &format!("case \"$1\" in\n--version) echo '2.1.332 (Claude Code)' ;;\nauth) if [ \"$2\" = status ]; then cat \"$dir/status\"; grep -q '\"loggedIn\": true' \"$dir/status\"; exit $?; fi\n{login};;\nesac\n"));
	fsx::write_text_atomic(&dir.join("max"), MAX).unwrap();
}

fn logged_in(view: &Json) -> &Json {
	&view["checks"].items().iter().find(|check| check["check"].as_str() == Some("loggedIn")).unwrap()["state"]
}

#[tokio::test(flavor = "multi_thread")]
async fn claude_code_signs_in_from_the_card_one_sign_in_at_a_time() {
	let dir = folder("agent-login");
	stand_ins(&dir);
	let app = app(&dir);
	let read = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default();

	let view = view_when(&app, |view| view["checking"] == Json::Bool(false)).await;
	assert_eq!((logged_in(&view).as_str(), view["failing"]["problem"].as_str()), (Some("failed"), Some("signedOut")));
	assert_eq!(send_login_code(&app, "good").await, Err(LoginError::NoLogin));
	assert_eq!(cancel_login(&app).await, Err(LoginError::NoLogin));

	// Claude Code opens its page itself, so there is none to open. One sign-in at a time: a second
	// start gives the running one's page.
	assert_eq!(start_login(&app).await, Ok(None));
	assert_eq!(start_login(&app).await, Ok(Some(LINK.to_owned())));
	assert_eq!(read("starts"), "started\n");
	assert_eq!(gs_json::stringify(&health_view(&app)["login"]), format!(r#"{{"url":"{LINK}","code":true}}"#));

	// The code goes to its input; it signs in, and the check runs again and finds the plan.
	send_login_code(&app, "good").await.unwrap();
	let view = view_when(&app, |view| logged_in(view).as_str() == Some("passed") && view["checking"] == Json::Bool(false)).await;
	assert_eq!((view["login"].clone(), view["failing"].clone()), (Json::Null, Json::Null));
	assert_eq!(view["checks"][3]["fact"].as_str(), Some("Ultra plan"));

	// A cancel ends the child by its own PID, and the card shows no sign-in.
	fsx::write_text_atomic(&dir.join("status"), SIGNED_OUT).unwrap();
	start_login(&app).await.unwrap();
	let pid = read("pid");
	assert!(alive(&pid));
	cancel_login(&app).await.unwrap();
	assert_eq!(health_view(&app)["login"], Json::Null);
	assert!(ended(&pid).await, "the cancelled sign-in's claude ended");

	// A wrong code fails it, and the card says why until the next sign-in.
	start_login(&app).await.unwrap();
	send_login_code(&app, "bad").await.unwrap();
	let view = view_when(&app, |view| view["login"]["failed"].as_str().is_some()).await;
	assert_eq!(view["login"]["failed"].as_str(), Some("The sign-in didn't work. Try again."));

	// Five minutes with no answer end it.
	start_login(&app).await.unwrap();
	assert_eq!(health_view(&app)["login"]["url"].as_str(), Some(LINK));
	clock::advance(5 * 60_000 + 1_000);
	let view = view_when(&app, |view| view["login"]["failed"].as_str().is_some()).await;
	assert_eq!(view["login"]["failed"].as_str(), Some("the sign-in didn't finish within 5 minutes"));
	assert_eq!(read("starts").lines().count(), 4);

	// Codex, picked meanwhile, is signed in. That says nothing about Claude Code's sign-in.
	let account = r#"{"account":{"type":"chatgpt","planType":"plus"},"requiresOpenaiAuth":true}"#;
	let answers = format!("read -r _; echo '{{\"id\":1,\"result\":{{}}}}'\nread -r _\nread -r _; echo '{{\"id\":2,\"result\":{account}}}'\ncat > /dev/null\n");
	program(&dir, "codex", &format!("if [ \"$1\" = --version ]; then echo 'codex-cli 0.169.0'; exit 0; fi\n{answers}"));
	let view = pick(&app, codex(&dir)).await;
	assert_eq!((logged_in(&view).as_str(), view["login"].clone()), (Some("passed"), Json::Null));
	let view = pick(&app, claude(&dir)).await;
	assert_eq!(view["login"]["failed"].as_str(), Some("the sign-in didn't finish within 5 minutes"));
	codex_signed_in_while_claude_code_was_picked(&dir).await;
	antigravity_refused_again_while_its_sign_in_waits(&dir).await;
	let _ = std::fs::remove_dir_all(&dir);
}

/// A Codex that reads its account as it starts, as the real one does. Its sign-in, once `finish`
/// is there, is written for the next start.
async fn codex_signed_in_while_claude_code_was_picked(dir: &Path) {
	let body = r#"if [ "$1" = --version ]; then echo 'codex-cli 0.169.0'; exit 0; fi
account=$(cat "$dir/account" 2>/dev/null || echo null)
while read -r line; do
	id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
	case "$line" in
	*account/login/start*)
		echo "{\"id\":$id,\"result\":{\"type\":\"chatgpt\",\"loginId\":\"l1\",\"authUrl\":\"https://auth.openai.com/a\"}}"
		tries=0
		while [ ! -e "$dir/finish" ] && [ $tries -lt 400 ]; do sleep 0.05; tries=$((tries + 1)); done
		echo '{"type":"chatgpt","planType":"plus"}' > "$dir/account"
		echo '{"method":"account/login/completed","params":{"loginId":"l1","success":true,"error":null}}' ;;
	*account/read*) echo "{\"id\":$id,\"result\":{\"account\":$account,\"requiresOpenaiAuth\":true}}" ;;
	*\"id\"*) echo "{\"id\":$id,\"result\":{}}" ;;
	esac
done
"#;
	program(dir, "codex", body);
	let app = app(dir);
	let view = pick(&app, codex(dir)).await;
	assert_eq!(logged_in(&view).as_str(), Some("failed"));
	assert_eq!(start_login(&app).await, Ok(Some("https://auth.openai.com/a".to_owned())));
	pick(&app, claude(dir)).await;
	let view = pick(&app, codex(dir)).await;
	assert_eq!((logged_in(&view).as_str(), view["login"]["url"].as_str()), (Some("failed"), Some("https://auth.openai.com/a")));
	fsx::write_text_atomic(&dir.join("finish"), "").unwrap();
	view_when(&app, |view| view["login"] == Json::Null && view["checking"] == Json::Bool(false) && logged_in(view).as_str() == Some("passed")).await;
}

/// An Antigravity whose account was ended: it still names it, and refuses every session. Picked
/// again while its sign-in waits, it is refused again, which the sign-in that ends well settles.
async fn antigravity_refused_again_while_its_sign_in_waits(dir: &Path) {
	let body = r#"case "$1 $2" in
--version*) echo 1.6.1 ;;
"login --no-browser") echo 'https://accounts.google.com/a'; read -r code; [ "$code" = good ] ;;
acp*) while read -r line; do
	id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
	case "$line" in
	*\"initialize\"*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
	*\"id\"*) echo "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"Authentication required\"}}" ;;
	esac
done ;;
esac
"#;
	program(dir, "agy", body);
	let app = app(dir);
	let signed_in = |state: &str| {
		let state = Some(state.to_owned());
		move |view: &Json| view["checking"] == Json::Bool(false) && logged_in(view).as_str() == state.as_deref()
	};
	let agy = || Runtime::antigravity(env(dir), None);
	pick(&app, agy()).await;
	agent_model_list(&app).await.unwrap_err();
	view_when(&app, signed_in("failed")).await;
	assert_eq!(start_login(&app).await, Ok(Some("https://accounts.google.com/a".to_owned())));
	pick(&app, claude(dir)).await;
	pick(&app, agy()).await;
	agent_model_list(&app).await.unwrap_err();
	view_when(&app, signed_in("failed")).await;
	send_login_code(&app, "good").await.unwrap();
	view_when(&app, |view| view["login"] == Json::Null && signed_in("passed")(view)).await;
}
