//! The fleet desktop app's native side (the "app shell"). It plays the part the TUI process
//! plays: it reads from the fleet server (`connect`), makes changes with the same `fleet-core`
//! functions the TUI calls (`actions`), and runs terminals (`terminal`). The window is React.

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
        .manage(actions::Previews::default())
        .invoke_handler(tauri::generate_handler![
            connect::connect,
            connect::fetch_list,
            connect::fetch_review,
            connect::refresh,
            connect::server_restart,
            actions::config_info,
            actions::choices,
            actions::start,
            actions::review_start,
            actions::send_message,
            actions::stop,
            actions::rename_task,
            actions::plan_url,
            actions::close_plan,
            actions::close_apply,
            actions::gc_plan,
            actions::gc_apply,
            actions::push,
            actions::pull,
            actions::focus,
            actions::machine_action,
            actions::views_load,
            actions::views_set_prefs,
            actions::views_set_projects,
            actions::new_task,
            actions::agent_add,
            actions::term_add,
            actions::task_stop,
            actions::task_restart,
            actions::task_model,
            actions::task_models,
            actions::task_send,
            actions::task_edit,
            actions::task_push,
            actions::task_pull,
            actions::task_changes,
            actions::screen_lines,
            actions::open_editor,
            actions::task_close_plan,
            actions::task_close_apply,
            terminal::pty_open,
            terminal::pty_write,
            terminal::pty_resize,
            terminal::pty_close,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the fleet app");
}
