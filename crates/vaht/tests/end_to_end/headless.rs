//! Leak tests: vaht running headless, driven by real Wayland clients.
//!
//! Each test opens and closes windows from test clients, stops vaht with
//! SIGTERM and reads its exit report. It must show every window, frame,
//! client and capture session gone, and as many open descriptors as at
//! startup: anything else is a leak.

use std::path::Path;

use vaht_test_support::{HeadlessVaht, TestClient, TestLayer};

use crate::common::{EXECUTABLE, FakeSessionTools, catch_up_log};

/// Starts a headless vaht for one test.
fn start_vaht() -> HeadlessVaht {
    HeadlessVaht::start(Path::new(EXECUTABLE))
}

#[test]
fn windows_are_shown_and_leave_nothing_behind_when_closed() {
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(3);
    client.close_windows();
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

/// Room made later, once threads run, holds up whatever opened a file.
#[test]
fn there_is_room_for_descriptors_from_the_start() {
    let vaht = start_vaht();
    let room: u32 = vaht
        .status()
        .field("FDSize:")
        .and_then(|room| room.parse().ok())
        .expect("the kernel says how much room there is");
    assert!(room >= 1024, "room for {room}");
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn many_clients_coming_and_going_leave_nothing_behind() {
    const ROUNDS: usize = 20;
    const WINDOWS_PER_CLIENT: usize = 5;
    let vaht = start_vaht();
    for _ in 0..ROUNDS {
        let mut client = TestClient::connect(vaht.socket());
        client.open_windows(WINDOWS_PER_CLIENT);
        client.close_windows();
    }
    vaht.wait_for_disconnections(ROUNDS);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_client_that_disconnects_with_windows_open_leaves_nothing_behind() {
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(4);
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_client_that_only_takes_screenshots_leaves_nothing_behind() {
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    let _ = client.screenshot();
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn screenshots_leave_nothing_behind() {
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    for _ in 0..5 {
        let _ = client.screenshot();
    }
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn clients_find_the_protocols_everyday_programs_use() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let client = TestClient::connect(vaht.socket());
    let interfaces = client.global_interfaces();
    for expected in [
        "ext_data_control_manager_v1",
        "ext_foreign_toplevel_list_v1",
        "wl_compositor",
        "wl_data_device_manager",
        "wl_fixes",
        "wl_seat",
        "wl_shm",
        "wp_alpha_modifier_v1",
        "wp_commit_timing_manager_v1",
        "wp_content_type_manager_v1",
        "wp_cursor_shape_manager_v1",
        "wp_fifo_manager_v1",
        "wp_fractional_scale_manager_v1",
        "wp_pointer_warp_v1",
        "wp_presentation",
        "wp_single_pixel_buffer_manager_v1",
        "wp_viewporter",
        "xdg_activation_v1",
        "xdg_system_bell_v1",
        "xdg_toplevel_tag_manager_v1",
        "xdg_wm_base",
        "zwlr_data_control_manager_v1",
        "zwp_pointer_gestures_v1",
        "zwp_primary_selection_device_manager_v1",
        "zxdg_decoration_manager_v1",
        "zxdg_exporter_v2",
        "zxdg_importer_v2",
    ] {
        assert!(
            interfaces.iter().any(|name| name == expected),
            "{expected} missing: {interfaces:?}"
        );
    }
    assert_eq!(
        interfaces
            .iter()
            .filter(|name| *name == "zwp_primary_selection_device_manager_v1")
            .count(),
        1,
        "one primary selection"
    );
    assert!(
        !interfaces.iter().any(|name| name == "zwp_linux_dmabuf_v1"),
        "the software renderer cannot import GPU buffers, so clients must not be offered them"
    );
}

#[test]
fn layer_surfaces_leave_nothing_behind() {
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_bar(TestLayer::Top, 30, true, [200, 10, 10]);
    client.open_backdrop(TestLayer::Background, [10, 200, 10]);
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn what_a_client_held_is_let_go_a_few_frames_after_it_leaves_not_one() {
    // A frame holds what it draws until it ends, and the renderer what the
    // last drew until the next replaces it: so what a client that left held
    // is let go over a few frames, and vaht says so after the last.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_bar(TestLayer::Top, 30, true, [200, 10, 10]);
    client.open_backdrop(TestLayer::Background, [10, 200, 10]);
    drop(client);
    vaht.wait_for_disconnections(1);
    let frames = vaht.frames_drawn_between("client disconnected", "client resources released");
    assert!(frames >= 3, "{frames} frames between leaving and release");
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_client_leaving_just_before_vaht_stops_leaves_nothing_behind() {
    // No waiting for the frame that lets go of its buffers: vaht finishes
    // that itself before it measures, so the signal's timing does not show.
    let vaht = HeadlessVaht::start(Path::new(EXECUTABLE));
    let mut client = TestClient::connect(vaht.socket());
    client.open_bar(TestLayer::Top, 30, true, [200, 10, 10]);
    client.open_backdrop(TestLayer::Background, [10, 200, 10]);
    drop(client);
    vaht.wait_for_logged("client disconnected", 1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn a_window_drawing_again_has_no_output_areas_worked_out() {
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.redraw_reported(0, [0x20, 0x40, 0x80]);
    let worked_out = vaht.logged_count("output areas worked out");
    assert!(worked_out > 0, "they are worked out as vaht starts");
    for shade in 0..5 {
        client.redraw_reported(0, [shade, 0x40, 0x80]);
    }
    assert_eq!(
        vaht.logged_count("output areas worked out"),
        worked_out,
        "nothing that decides them changed"
    );
}

#[test]
fn a_window_drawing_again_has_nothing_else_gone_through() {
    const GONE_THROUGH: &str = "went through all vaht paints";
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(1);
    client.redraw_reported(0, [0x20, 0x40, 0x80]);
    catch_up_log(&vaht);
    let before = vaht.logged_count(GONE_THROUGH);
    assert!(before > 0, "vaht paints its own parts as it starts");
    for shade in 0..5 {
        client.redraw_reported(0, [shade, 0x40, 0x80]);
    }
    catch_up_log(&vaht);
    assert_eq!(
        vaht.logged_count(GONE_THROUGH),
        before,
        "only the window drew"
    );
    client.retitle_window(0, "renamed");
    vaht.wait_for_logged(GONE_THROUGH, before + 1);
}

#[test]
fn many_windows_committing_at_once_are_followed_together() {
    const WINDOWS: usize = 20;
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(WINDOWS);
    catch_up_log(&vaht);
    let looked = vaht.logged_count("looked for what is under the pointer");
    client.draw_window_icons(16, [0x20, 0x40, 0x80]);
    catch_up_log(&vaht);
    let looks = vaht.logged_count("looked for what is under the pointer") - looked;
    // The commits may come in a few parts, with a frame or two between them.
    assert!(
        (1..WINDOWS / 2).contains(&looks),
        "{looks} times for {WINDOWS} commits"
    );
}

#[test]
fn a_client_leaving_after_its_windows_closed_and_were_redrawn_leaves_nothing_behind() {
    // The frame after the windows close is drawn before the client leaves,
    // so only the client's leaving can prompt the cleanup frame that
    // wait_for_disconnections waits for.
    let vaht = start_vaht();
    let mut client = TestClient::connect(vaht.socket());
    client.open_windows(2);
    let drawn = vaht.logged_count("frame drawn");
    client.close_windows();
    vaht.wait_for_logged("frame drawn", drawn + 1);
    drop(client);
    vaht.wait_for_disconnections(1);
    vaht.stop().assert_nothing_left_behind();
}

#[test]
fn programs_are_told_to_prefer_wayland() {
    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let written = directory.path().join("toolkits");
    let script = format!(
        "#!/bin/sh\necho \"$QT_QPA_PLATFORM|$SDL_VIDEODRIVER\" > {}\n",
        written.display()
    );
    let _vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("autostart", &script)]);
    let toolkits = vaht_test_support::wait_for_file(&written, |text| text.ends_with('\n'));
    assert_eq!(toolkits, "wayland;xcb|wayland,x11\n");
}

#[test]
fn the_activation_environment_learns_of_the_session_and_forgets_it_on_exit() {
    // Slow, so autostart racing it would find nothing.
    let tools = FakeSessionTools::new("0.2");
    let (calls, seen) = (tools.calls.clone(), tools.directory.path().join("seen"));
    let vaht = HeadlessVaht::start_with_environment(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                b"[session]\nupdate_activation_environment = \"always\"\n",
            ),
            (
                "autostart",
                format!(
                    "#!/bin/sh\ncat {calls} > {seen}.part; mv {seen}.part {seen}\n",
                    calls = calls.display(),
                    seen = seen.display(),
                )
                .as_bytes(),
            ),
        ],
        &[("PATH", &tools.path())],
    );
    let autostarted = vaht_test_support::wait_for_file(&seen, |_| true);
    assert!(
        autostarted.contains("WAYLAND_DISPLAY"),
        "autostart runs once services can find the session: {autostarted:?}"
    );
    let exported =
        vaht_test_support::wait_for_file(&calls, |text| text.contains("WAYLAND_DISPLAY"));
    assert!(
        exported.starts_with("--systemd WAYLAND_DISPLAY XDG_CURRENT_DESKTOP"),
        "{exported}"
    );
    assert!(
        exported.contains(
            "systemctl --user stop vaht-session.target xdg-desktop-portal*.service\n\
             systemctl --user reset-failed xdg-desktop-portal*.service\n\
             systemctl --user start vaht-session.target\n"
        ),
        "the session target starts afresh after the export: {exported}"
    );
    assert!(
        autostarted.contains("systemctl --user start"),
        "and once the session's services run: {autostarted:?}"
    );
    let _report = vaht.stop();
    let all = vaht_test_support::wait_for_file(&calls, |text| text.contains("WAYLAND_DISPLAY="));
    assert!(all.contains("XDG_CURRENT_DESKTOP= "), "{all}");
    let ending = &all[all.rfind("systemctl --user stop").expect("stopped at exit")..];
    assert!(
        ending.contains("WAYLAND_DISPLAY="),
        "the target stops before the environment is emptied: {all}"
    );
}

#[test]
fn the_sessions_services_start_once_xwayland_is_ready_and_before_autostart() {
    let tools = FakeSessionTools::new("0");
    let seen = tools.directory.path().join("seen");
    let _vaht = HeadlessVaht::start_with_xwayland_and_environment(
        Path::new(EXECUTABLE),
        &[
            (
                "settings.toml",
                b"[session]\nupdate_activation_environment = \"always\"\n",
            ),
            (
                "autostart",
                format!(
                    "#!/bin/sh\ncat {calls} > {seen}.part; mv {seen}.part {seen}\n",
                    calls = tools.calls.display(),
                    seen = seen.display(),
                )
                .as_bytes(),
            ),
        ],
        &[("PATH", &tools.path())],
    );
    let autostarted = vaht_test_support::wait_for_file(&seen, |_| true);
    let (before, _) = autostarted
        .split_once("systemctl --user start vaht-session.target")
        .expect("the services were started before autostart ran");
    assert!(
        before.contains(" DISPLAY "),
        "the services find Xwayland: {autostarted}"
    );
}

#[test]
fn the_activation_environment_follows_its_setting_while_vaht_runs() {
    let tools = FakeSessionTools::new("0");
    let vaht = HeadlessVaht::start_with_environment(
        Path::new(EXECUTABLE),
        &[(
            "settings.toml",
            b"[session]\nupdate_activation_environment = \"never\"\n",
        )],
        &[("PATH", &tools.path())],
    );
    let rewrite = |value: &str| {
        let reloads = vaht.logged_count("configuration reloaded");
        std::fs::write(
            vaht.config_directory().join("settings.toml"),
            format!("[session]\nupdate_activation_environment = \"{value}\"\n"),
        )
        .expect("the settings are written");
        vaht.wait_for_logged("configuration reloaded", reloads + 1);
    };
    rewrite("always");
    let told = vaht_test_support::wait_for_file(&tools.calls, |text| {
        text.contains("systemctl --user start vaht-session.target")
    });
    assert!(told.contains("WAYLAND_DISPLAY"), "{told}");
    rewrite("never");
    let forgotten =
        vaht_test_support::wait_for_file(&tools.calls, |text| text.contains("WAYLAND_DISPLAY="));
    assert!(
        forgotten
            .rfind("systemctl --user stop")
            .is_some_and(|stop| { forgotten[stop..].contains("WAYLAND_DISPLAY=") }),
        "the session target stops, then the environment is emptied: {forgotten}"
    );
}

#[test]
fn a_headless_vaht_leaves_the_activation_environment_alone() {
    let directory =
        tempfile::tempdir().expect("the system's temporary directory takes new directories");
    let marker = directory.path().join("started");
    let script = format!("#!/bin/sh\ntouch {}\n", marker.display());
    let vaht = HeadlessVaht::start_with_config(Path::new(EXECUTABLE), &[("autostart", &script)]);
    // Autostart runs after the export would have been logged.
    let _ = vaht_test_support::wait_for_file(&marker, |_| true);
    assert_eq!(vaht.logged_count("activation environment updated"), 0);
}
