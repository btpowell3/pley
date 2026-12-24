//! The fake server for `--fixtures`, and the sign-in to it through the device code, as a TV does.

use std::path::{Path, PathBuf};

use pley_core::auth::{DeviceSignIn, LinkEnd, LinkState, Tokens};
use pley_core::{Api, Cancel, Http, Store};
use pley_fixtures::{FixtureServer, Options};

/// Makes the sample drive of `--drive fixtures` in the data folder; where it is.
pub fn sample_drive(data: &Path) -> Result<PathBuf, String> {
    let dir = data.join("drive");
    pley_fixtures::write_sample_drive(&dir).map_err(|e| format!("the sample drive wasn't made: {e}"))?;
    Ok(dir)
}

/// Starts the fake server and signs in to it as a TV does: a device code, approved at once by the
/// fake household, polled for the tokens, which are kept in `store`; the server becomes the one in
/// use. The server must live as long as the app.
///
/// `media`: the folder of its sample videos, where the app can't read the repository's.
pub fn sign_in_to_fixtures(store: &Store, http: &Http, media: Option<PathBuf>) -> Result<FixtureServer, String> {
    // Tokens kept from an earlier run sign in again; the device grant asks for polls a second apart.
    let options = Options {
        adopt_unknown_tokens: true,
        device_interval_secs: 1,
        audiobooks: true,
        media_dir: media,
        ..Options::default()
    };
    let server = FixtureServer::start_with(options).map_err(|e| format!("the fake server didn't start: {e}"))?;
    let url = server.url().to_string();
    log::info!("the fake server listens at {url}");

    let mut scope = String::new();
    let end = DeviceSignIn::new(http.clone()).run(
        &url,
        None,
        &mut |state| {
            if let LinkState::Code(code) = &state {
                scope = code.scope.clone();
            }
        },
        &Cancel::new(),
    );
    let tokens = match end {
        LinkEnd::SignedIn(tokens) => tokens,
        other => return Err(format!("the fake server's sign-in ended: {other:?}")),
    };
    let issuer = tokens.issuer.clone();
    Tokens::shared(&issuer, store, http).install(tokens, &scope).map_err(|e| format!("tokens not kept: {e}"))?;
    let name = Api::new(http.clone(), &issuer, Tokens::shared(&issuer, store, http))
        .reachable(std::time::Duration::from_secs(5))
        .map(|info| info.name)
        .unwrap_or_else(|_| "Pley".into());
    store.set_active_server(Some(&issuer)).map_err(|e| e.to_string())?;
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    store.remember_server(&issuer, &name, None, now_ms).map_err(|e| e.to_string())?;
    log::info!("signed in to the fake server");
    Ok(server)
}
