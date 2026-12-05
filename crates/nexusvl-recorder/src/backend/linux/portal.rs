// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/portal.rs in NexusVL (AGPL-3.0-or-later).

//! xdg-desktop-portal ScreenCast session (W-L1).
//!
//! The portal shows the system picker (screen or window), grants a PipeWire
//! remote fd + node id, and remembers the choice via a restore token until the
//! user picks again. Ported from ObsLite `src/linux/portal.rs` — same flow,
//! English errors, token under the NexusVL config dir.
//!
//! Not ported (later waves): the session `Closed` D-Bus watch and the
//! crash-restart loop (W-L3 polish), `forget` for picker re-selection.

use std::os::fd::OwnedFd;
use std::path::PathBuf;

use ashpd::desktop::screencast::{
    CursorMode, OpenPipeWireRemoteOptions, Screencast, SelectSourcesOptions, SourceType,
    StartCastOptions,
};
use ashpd::desktop::{CreateSessionOptions, PersistMode, Session};

/// A running screencast: the PipeWire connection and node to read from.
/// Dropping it closes the portal session (and the desktop's "sharing"
/// indicator) right away.
pub struct Cast {
    pub fd: OwnedFd,
    pub node: u32,
    session: Session<Screencast>,
}

impl Drop for Cast {
    fn drop(&mut self) {
        let _ = pollster::block_on(self.session.close());
    }
}

fn config_dir() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return Some(PathBuf::from(xdg));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"))
}

fn token_path() -> Option<PathBuf> {
    Some(config_dir()?.join("nexusvl").join("screencast-token"))
}

/// Asks the portal for a stream; shows the dialog unless an earlier choice can
/// be restored. Blocks for as long as the user takes in the picker — callers
/// must run this off the async runtime (the backend `start` contract allows
/// blocking while the OS grants the capture).
pub fn start(cursor: bool) -> Result<Cast, String> {
    let token = token_path().and_then(|p| std::fs::read_to_string(p).ok());
    let result = pollster::block_on(async {
        let proxy = Screencast::new().await?;
        let session = proxy.create_session(CreateSessionOptions::default()).await?;
        let cursor = if cursor {
            CursorMode::EMBEDDED
        } else {
            CursorMode::HIDDEN
        };
        let options = SelectSourcesOptions::default()
            .set_cursor_mode(cursor)
            .set_sources(SourceType::MONITOR | SourceType::WINDOW)
            .set_multiple(false)
            .set_restore_token(token.as_deref())
            .set_persist_mode(PersistMode::ExplicitlyRevoked);
        proxy.select_sources(&session, options).await?;
        let streams = proxy
            .start(&session, None, StartCastOptions::default())
            .await?
            .response()?;
        let node = streams
            .streams()
            .first()
            .map(|s| s.pipe_wire_node_id());
        let new_token = streams.restore_token().map(str::to_owned);
        let fd = proxy
            .open_pipe_wire_remote(&session, OpenPipeWireRemoteOptions::default())
            .await?;
        Ok::<_, ashpd::Error>((session, fd, node, new_token))
    });
    let (session, fd, node, new_token) = result.map_err(|e| match e {
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => {
            "screen or window selection was cancelled".to_owned()
        }
        e => e.to_string(),
    })?;
    // Restore tokens are single use: keep the new one for next time.
    if let (Some(token), Some(path)) = (new_token, token_path()) {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(&path));
        let _ = std::fs::write(path, token);
    }
    let node = node.ok_or_else(|| "the portal returned no stream".to_owned())?;
    Ok(Cast { fd, node, session })
}
