//! Wayland shortcuts are chosen by the desktop and can change during a session.

use ashpd::{
    desktop::global_shortcuts::{GlobalShortcuts, NewShortcut, Shortcut},
    zvariant::{self, LE, OwnedObjectPath, serialized::Context},
};
use futures_util::{StreamExt, pin_mut, select};

const CAPTURE: &str = "capture";

/// Start listening without blocking the UI. An unavailable shortcut leaves
/// capture from the menu and the --capture launcher independent of this session.
pub fn bind(
    on_press: impl Fn() + Send + Sync + 'static,
    on_status: impl Fn(Result<String, String>) + Send + Sync + 'static,
) {
    let rt = match crate::wayland::runtime() {
        Ok(rt) => rt,
        Err(_) => {
            on_status(Err(
                "Cannot start the shortcut portal. Use the launcher.".into()
            ));
            return;
        }
    };
    rt.spawn(async move {
        if let Err(error) = listen(on_press, &on_status).await {
            on_status(Err(format!(
                "The desktop did not register a shortcut. Use the launcher or bind --capture in desktop settings. {error}"
            )));
        }
    });
}

async fn listen(
    on_press: impl Fn(),
    on_status: impl Fn(Result<String, String>),
) -> ashpd::Result<()> {
    let portal = GlobalShortcuts::new().await?;
    let session = portal.create_session().await?;

    // ashpd serializes a Session as its object path but keeps path() private.
    // Match both session and shortcut ID when the bus connection is shared.
    let bytes = zvariant::to_bytes(Context::new_dbus(LE, 0), &session)?;
    let (path, _) = bytes.deserialize::<OwnedObjectPath>()?;
    let mut activated = portal.receive_activated().await?.fuse();
    let mut changed = portal.receive_shortcuts_changed().await?.fuse();
    let closed = session.receive_closed().await?.fuse();
    pin_mut!(closed);

    let result = async {
        let saved = portal.list_shortcuts(&session).await?.response()?;
        let initial = match trigger(saved.shortcuts()) {
            Ok(name) => Ok(name),
            Err(_) => {
                let shortcut = NewShortcut::new(CAPTURE, "Take a screenshot with LumenShot")
                    .preferred_trigger("Print");
                let response = portal.bind_shortcuts(&session, &[shortcut], None).await?.response()?;
                trigger(response.shortcuts())
            }
        };
        let mut enabled = initial.is_ok();
        on_status(initial);
        loop {
            select! {
                press = activated.next() => {
                    let Some(press) = press else { break };
                    if enabled && press.session_handle() == path.as_ref() && press.shortcut_id() == CAPTURE {
                        on_press();
                    }
                },
                update = changed.next() => {
                    let Some(update) = update else { break };
                    if update.session_handle() == path.as_ref() {
                        let status = trigger(update.shortcuts());
                        enabled = status.is_ok();
                        on_status(status);
                    }
                },
                _ = closed.next() => break,
            }
        }
        on_status(Err("The desktop closed the shortcut session. Use the launcher.".into()));
        Ok(())
    }.await;
    let _ = session.close().await;
    result
}

fn trigger(shortcuts: &[Shortcut]) -> Result<String, String> {
    binding(shortcuts.iter().map(|s| (s.id(), s.trigger_description())))
}

fn binding<'a>(shortcuts: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<String, String> {
    shortcuts
        .into_iter()
        .find(|(id, trigger)| *id == CAPTURE && !trigger.trim().is_empty())
        .map(|(_, trigger)| trigger.to_owned())
        .ok_or_else(|| {
            "No capture shortcut assigned. Use the launcher or bind --capture in desktop settings."
                .into()
        })
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_only_assigned_capture_triggers() {
        assert!(binding([("other", "F1")]).is_err());
        assert!(binding([(CAPTURE, " ")]).is_err());
        assert_eq!(
            binding([("other", "F1"), (CAPTURE, "Meta+S")]).unwrap(),
            "Meta+S"
        );
    }
}
