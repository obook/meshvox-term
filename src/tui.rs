//! tui.rs
//! Screens and main loop: start menu (Normal or Hacker look), the Hacker boot log, then the
//! app. Each turn applies the radio's updates, draws and turns a key into an app action or
//! a radio command.
//!
//! Author: O. Booklage
//! Date: October 2026
//! Licence: GPL-3.0

use std::time::Duration;

use crate::{app, history, radio, ui};

/// Start menu, then (Hacker only) the boot log, then the app.
#[derive(Clone, Copy)]
enum Screen {
    Menu(ui::Theme),
    Boot(std::time::Instant),
    Main(ui::Theme),
}

/// Run the screens until the user quits; radio updates arrive on `rx`, commands leave on `cmds`.
/// The names the radio gives are saved in `names_path` for the next start.
pub fn run_tui(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut app::App,
    map: &mut ui::MapState,
    rx: &std::sync::mpsc::Receiver<radio::FromRadio>,
    cmds: &tokio::sync::mpsc::UnboundedSender<radio::ToRadio>,
    names_path: &std::path::Path,
) -> anyhow::Result<()> {
    use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
    let mut screen = Screen::Menu(ui::Theme::Normal);
    let mut saved = history::Names {
        channels: app.channels.clone(),
        nodes: app.names.clone(),
        regions: app.regions.clone(),
    };
    while !app.quit {
        while let Ok(update) = rx.try_recv() {
            app.apply(update);
        }
        if app.channels != saved.channels || app.names != saved.nodes || app.regions != saved.regions {
            saved = history::Names {
                channels: app.channels.clone(),
                nodes: app.names.clone(),
                regions: app.regions.clone(),
            };
            if let Err(e) = history::save_names(names_path, &saved) {
                tracing::warn!("names not saved: {e}");
            }
        }
        if let Screen::Boot(start) = screen {
            if start.elapsed() >= ui::BOOT {
                screen = Screen::Main(ui::Theme::Hacker);
            }
        }
        terminal.draw(|frame| match screen {
            Screen::Menu(theme) => ui::draw_menu(frame, theme, app.ascii),
            Screen::Boot(start) => ui::draw_boot(frame, start.elapsed()),
            Screen::Main(theme) => ui::draw(frame, app, map, theme),
        })?;
        // On the Linux console the map's pixels go over the text; once it leaves the screen,
        // the console only erases them by drawing every cell again.
        if map.paint() {
            terminal.clear()?;
        }
        // The map's real size, for the next fit of the view.
        if let (Screen::Main(_), Some(px)) = (screen, map.size_px()) {
            app.set_map_px(px);
        }
        if !event::poll(Duration::from_millis(100))? {
            continue;
        }
        let key = match event::read()? {
            Event::Key(key) => key,
            // A font change resizes the terminal too: the map needs the new cell size.
            Event::Resize(..) if !app.ascii => {
                map.remeasure();
                continue;
            }
            _ => continue,
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match screen {
            Screen::Menu(_)
                if key.modifiers.contains(KeyModifiers::CONTROL)
                    && key.code == KeyCode::Char('c') =>
            {
                app.quit = true
            }
            Screen::Menu(theme) => match ui::menu_key(theme, key.code) {
                ui::Menu::Choose(theme) => screen = Screen::Menu(theme),
                ui::Menu::Start(ui::Theme::Normal) => screen = Screen::Main(ui::Theme::Normal),
                ui::Menu::Start(ui::Theme::Hacker) => {
                    screen = Screen::Boot(std::time::Instant::now())
                }
                ui::Menu::Quit => app.quit = true,
            },
            Screen::Boot(_) => screen = Screen::Main(ui::Theme::Hacker), // a key skips the boot log
            Screen::Main(_) => {
                if let Some(cmd) = app.key(key) {
                    if let Err(e) = cmds.send(cmd) {
                        app.apply(e.0.failed("radio task stopped".into()));
                    }
                }
            }
        }
    }
    // Map pixels left on the Linux console would stay under the shell.
    terminal.clear()?;
    Ok(())
}
