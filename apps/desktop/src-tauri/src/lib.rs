//! The fleet desktop app's native side (the "app shell"). It connects the window to the fleet
//! server (`connect`: lists, events, and every write through `request`), runs terminals
//! (`terminal`), and does what only this computer's desktop can (`actions`). The window is
//! React.

mod actions;
mod connect;
mod terminal;

pub fn run() {
    connect::fix_path();
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(connect::Link::default())
        .manage(terminal::Ptys::default())
        .invoke_handler(tauri::generate_handler![
            connect::connect,
            connect::fetch_list,
            connect::fetch_review,
            connect::refresh,
            connect::request,
            connect::chat_subscribe,
            connect::chat_unsubscribe,
            connect::server_restart,
            actions::plan_url,
            actions::views_seed,
            actions::screen_lines,
            actions::open_editor,
            terminal::pty_open,
            terminal::pty_write,
            terminal::pty_resize,
            terminal::pty_close,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the fleet app");
}
