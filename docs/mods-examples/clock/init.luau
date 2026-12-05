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
        rusty.timer.cancel(timer)
    end
    tick()
    local interval = if rusty.settings.get("show_seconds") then 1000 else 5000
    timer = rusty.timer.every(interval, tick)
end

rusty.on("startup", start)

-- The event does not say what changed yet (docs/MODS.md, 9.0), so the clock starts again on
-- every reload; that only re-reads its two settings.
rusty.on("config_reloaded", start)

rusty.on("shutdown", function()
    if timer then
        rusty.timer.cancel(timer)
        timer = nil
    end
end)
