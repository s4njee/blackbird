//! Blackbird's desktop app (`blackbird-desktop`).

use blackbird_app::assets::{Assets, load_fonts};
use blackbird_app::instance;
use blackbird_app::shell::Shell;
use blackbird_app::state::UiState;
use blackbird_app::theme::{self, AppTheme};
use blackbird_core::Config;
use gpui::{
    App, AppContext, Bounds, TitlebarOptions, WindowBounds, WindowOptions, point, px, size,
};

fn main() {
    // Settings made under the old name (E33.1); before logging starts, as it reads the
    // environment.
    let renamed = blackbird_core::legacy::start();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("BLACKBIRD_LOG")
                .unwrap_or_else(|_| "warn".into()),
        )
        .init();
    for message in renamed {
        tracing::warn!("{message}");
    }
    blackbird_app::crash::install(blackbird_app::crash::dir());
    let config_path = std::env::var_os("BLACKBIRD_CONFIG")
        .map(Into::into)
        .unwrap_or_else(Config::default_path);
    let state_path = std::env::var_os("BLACKBIRD_STATE")
        .map(Into::into)
        .unwrap_or_else(UiState::default_path);
    let state = UiState::load(&state_path);

    // A second launch hands its links to the running instance and exits (E6.2).
    let cwd = std::env::current_dir().unwrap_or_default();
    let args = instance::normalize(std::env::args().skip(1), &cwd);
    let socket = instance::socket_path();
    let single = std::env::var_os("BLACKBIRD_MULTI_INSTANCE").is_none();
    if single {
        match instance::forward(&socket, &args) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => tracing::warn!("forwarding to the running instance: {e}"),
        }
    }
    let (forwarded_tx, forwarded) = async_channel::unbounded::<Vec<String>>();
    let opened_tx = forwarded_tx.clone();
    if single
        && let Err(e) = instance::listen(&socket, move |a| {
            let _ = forwarded_tx.send_blocking(a);
        })
    {
        tracing::warn!("listening on {}: {e}", socket.display());
    }

    // The window's icon on Wayland comes from an installed blackbird.desktop.
    if cfg!(target_os = "linux") {
        blackbird_app::desktop_entry::ensure();
    }

    let app = gpui_platform::application().with_assets(Assets);
    // macOS hands links and files opened from other apps or the Finder to the running app
    // (magnet: links, .torrent files as file:// URLs), at launch too.
    app.on_open_urls(move |urls| {
        tracing::info!("opened by the system: {urls:?}");
        let _ = opened_tx.send_blocking(instance::normalize(urls, std::path::Path::new("/")));
    });
    app.run(move |cx: &mut App| {
        load_fonts(cx);
        blackbird_app::actions::bind(cx);
        blackbird_app::prompt::bind(cx);
        cx.bind_keys(mkit::text_field::default_key_bindings());
        cx.bind_keys(mkit::context_menu::default_key_bindings());
        if let Ok(config) = Config::load(&config_path) {
            for name in blackbird_app::actions::bind_overrides(cx, &config.keys) {
                tracing::warn!("ignoring [keys] entry for unknown action {name:?}");
            }
        }
        // A theme must exist before the first frame; it is re-resolved once the window
        // knows the system appearance.
        cx.set_global(AppTheme::resolve(state.theme, true));

        let bounds = match state.window {
            Some(w) => {
                let b = Bounds {
                    origin: point(px(w.x), px(w.y)),
                    size: size(px(w.width), px(w.height)),
                };
                if w.maximized {
                    WindowBounds::Maximized(b)
                } else {
                    WindowBounds::Windowed(b)
                }
            }
            None => WindowBounds::Windowed(Bounds::centered(None, size(px(1440.), px(900.)), cx)),
        };
        let window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(bounds),
                    window_min_size: Some(size(px(900.), px(560.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Blackbird".into()),
                        ..Default::default()
                    }),
                    app_id: Some("blackbird".into()),
                    ..Default::default()
                },
                |window, cx| {
                    theme::apply(state.theme, window.appearance(), cx);
                    let shell = cx.new(|cx| Shell::new(config_path, state_path, state, window, cx));
                    let s = shell.clone();
                    let sock = socket.clone();
                    window.on_window_should_close(cx, move |window, cx| {
                        // Preferences › General: keep running in the tray (E25.4).
                        if s.read(cx).keeps_running_in_tray() {
                            s.update(cx, |shell, _| shell.save_window(window));
                            window.minimize_window();
                            return false;
                        }
                        s.update(cx, |shell, _| shell.save_window(window));
                        if single {
                            let _ = std::fs::remove_file(&sock);
                        }
                        cx.quit();
                        true
                    });
                    shell
                },
            )
            .expect("open main window");
        window
            .update(cx, |shell, window, cx| {
                let table = shell.table.clone();
                window.focus(&gpui::Focusable::focus_handle(table.read(cx), cx), cx);
                shell.add_args(&args, cx);
            })
            .ok();
        cx.spawn(async move |cx| {
            while let Ok(args) = forwarded.recv().await {
                let _ = window.update(cx, |shell, window, cx| {
                    shell.add_args(&args, cx);
                    window.activate_window();
                });
            }
        })
        .detach();
        cx.activate(true);
    });
}
