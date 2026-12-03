//! Agent setup actions (`SetupFoot`) for `AskPage`: OAuth sign-in, code submission, cancel,
//! agent update, health recheck, and switching the picked agent.

use gpui_kit::{AnyWindowHandle, Context, SharedString};
use gs_services::app::agent_folder::set_folder_agent;
use gs_services::app::agent_login::{cancel_login, send_login_code, start_login};
use gs_services::app::agent_update::start_update;

use super::ask::AskPage;
use crate::bridge;
use crate::records::ask::parse_folder_agent;
use crate::records::settings_agent::trigger_health_check;

impl AskPage {
	/// Opens a validated `http:`/`https:` link from `SetupFoot` (e.g. Install button).
	pub(crate) fn open_setup_link(&mut self, url: &str, cx: &mut Context<Self>) {
		if let Err(err) = crate::os::open::open_external_url(url) {
			self.setup_error = Some(SharedString::from(err));
			cx.notify();
		}
	}

	/// `SetupFoot`: starts OAuth sign-in for the picked agent and opens its URL in the browser.
	pub(crate) fn start_setup_login(&mut self, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		self._setup = bridge::run(
			cx,
			"ask-login",
			async move { start_login(&app).await.map_err(|err| err.message().to_owned()) },
			|page, result, cx| {
				page.setup_busy = false;
				match result {
					Ok(Ok(url)) => {
						if let Err(why) = crate::os::open::open_external_url(&url) {
							page.setup_error = Some(SharedString::from(why));
						}
						page.reload_health_and_models(cx);
					}
					Ok(Err(why)) | Err(why) => page.setup_error = Some(SharedString::from(why)),
				}
				cx.notify();
			},
		);
	}

	pub(super) fn send_setup_login_code(&mut self, code: String, window: AnyWindowHandle, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		self._setup = bridge::run(
			cx,
			"ask-login-code",
			async move { send_login_code(&app, &code).await.map_err(|err| err.message().to_owned()) },
			move |page, result, cx| {
				page.setup_busy = false;
				match result {
					Ok(Ok(())) => {
						let _ = window.update(cx, |_, window, cx| {
							page.login_code_input.update(cx, |input, cx| input.set_value("", window, cx));
						});
						page.reload_health_and_models(cx);
					}
					Ok(Err(why)) | Err(why) => page.setup_error = Some(SharedString::from(why)),
				}
				cx.notify();
			},
		);
	}

	pub(crate) fn cancel_setup_login(&mut self, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		self._setup = bridge::run(
			cx,
			"ask-login-cancel",
			async move { cancel_login(&app).await.map_err(|err| err.message().to_owned()) },
			|page, result, cx| {
				page.setup_busy = false;
				if let Ok(Err(why)) | Err(why) = result {
					eprintln!("[ask] cancel_login failed: {why}");
					page.setup_error = Some(SharedString::from(why));
				}
				page.reload_health_and_models(cx);
				cx.notify();
			},
		);
	}

	pub(crate) fn start_setup_update(&mut self, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		self._setup = bridge::run(
			cx,
			"ask-update",
			async move { start_update(&app).await },
			|page, result, cx| {
				page.setup_busy = false;
				match result {
					Ok(Ok(_)) => page.reload_health_and_models(cx),
					Ok(Err(why)) | Err(why) => page.setup_error = Some(SharedString::from(why)),
				}
				cx.notify();
			},
		);
	}

	pub(crate) fn recheck_setup(&mut self, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else { return };
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		self._setup = bridge::run(
			cx,
			"ask-recheck-health",
			async move { trigger_health_check(app).await },
			|page, result, cx| {
				page.setup_busy = false;
				match result {
					Ok(Ok(_)) => page.reload_health_and_models(cx),
					Ok(Err(why)) | Err(why) => page.setup_error = Some(SharedString::from(why)),
				}
				cx.notify();
			},
		);
	}

	pub(crate) fn switch_agent(&mut self, agent_name: &'static str, cx: &mut Context<Self>) {
		if self.setup_busy {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.health.agent = SharedString::from(agent_name);
			self.health.askable = true;
			self.health.title = None;
			cx.notify();
			return;
		};
		self.setup_busy = true;
		self.setup_error = None;
		cx.notify();
		let agent = parse_folder_agent(agent_name);
		self._setup = bridge::read(
			cx,
			"ask-switch-agent",
			move || set_folder_agent(&app, agent),
			|page, result, cx| {
				page.setup_busy = false;
				match result {
					Ok(Ok(_)) => page.reload_health_and_models(cx),
					Ok(Err(why)) | Err(why) => page.setup_error = Some(SharedString::from(why)),
				}
				cx.notify();
			},
		);
	}
}
