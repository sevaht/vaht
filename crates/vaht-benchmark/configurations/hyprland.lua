-- Floating windows without what the other compositors do not do: animations,
-- blur, shadows, rounded corners, Hyprland's own wallpaper and its notices.
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = 1 })

hl.config({
    decoration = {
        rounding = 0,
        shadow = { enabled = false },
        blur = { enabled = false },
    },
    animations = { enabled = false },
    misc = {
        force_default_wallpaper = 0,
        disable_hyprland_logo = true,
        disable_splash_rendering = true,
        disable_watchdog_warning = true,
        vrr = 0,
    },
    ecosystem = { no_update_news = true, no_donation_nag = true },
    xwayland = { enabled = false },
})

hl.window_rule({
    name = "benchmark-windows",
    match = { class = "vaht-benchmark" },
    float = true,
})
