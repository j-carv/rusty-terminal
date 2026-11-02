-- Needs phase 2: rusty.settings.get, rusty.time.format, rusty.timer.every, rusty.ui.status.segment are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Clock segment on the right of the status bar.
-- The timer is the only timer of this mod. It exists only while the mod is enabled,
-- and the API pauses it while the window is unfocused or minimized.

local timer = nil

local function tick()
    local pattern = if rusty.settings.get("format") == "12h" then "%I:%M" else "%H:%M"
    if rusty.settings.get("show_seconds") then
        pattern = pattern .. ":%S"
    end
    rusty.ui.status.segment{
        id = "clock",
        text = rusty.time.format(pattern),
        color = "muted",
        align = "right",
    }
end

local function start()
    if timer then
        timer:cancel()
    end
    tick()
    local interval = if rusty.settings.get("show_seconds") then 1000 else 5000
    timer = rusty.timer.every(interval, tick)
end

rusty.on("startup", start)

rusty.on("config_reloaded", function(ev)
    for _, key in ev.changed do
        if string.find(key, "mods.clock.", 1, true) == 1 then
            start()
            return
        end
    end
end)

rusty.on("shutdown", function()
    if timer then
        timer:cancel()
        timer = nil
    end
end)
