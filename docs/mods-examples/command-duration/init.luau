-- Needs phase 2: rusty.pane.info, rusty.settings.get, rusty.str.truncate, rusty.ui.tab.clear, rusty.ui.tab.decorate, rusty.notify(text, opts) are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Command duration badge.
-- A long command that ends in a tab the user is not looking at leaves a badge on that tab
-- (its duration, green on success, red on failure) until the tab is focused again.
-- The built-in shell_integration.notify_after_secs only flashes the taskbar; this adds the badge
-- and a notification with the duration and the exit code.

local badged = {} -- tab id -> true while its badge is shown

local function format_duration(ms: number): string
    local seconds = math.floor(ms / 1000)
    if seconds < 60 then
        return seconds .. "s"
    end
    if seconds < 3600 then
        return math.floor(seconds / 60) .. "m" .. (seconds % 60) .. "s"
    end
    return math.floor(seconds / 3600) .. "h" .. math.floor((seconds % 3600) / 60) .. "m"
end

rusty.on("command_finished", function(ev)
    local duration = ev.duration_ms
    if duration == nil or duration < rusty.settings.get("threshold_s") * 1000 then
        return
    end
    local info = rusty.pane.info(ev.pane)
    if info == nil or info.visible then
        return -- the user is looking at this tab
    end
    local failed = ev.exit_code ~= nil and ev.exit_code ~= 0
    local text = format_duration(duration)
    rusty.ui.tab.decorate(ev.tab, {
        color = if failed then "error" else "success",
        badge = rusty.str.truncate(text, 4),
    })
    badged[ev.tab] = true
    if rusty.settings.get("notify") then
        local summary = if failed
            then string.format("Failed with exit code %d after %s", ev.exit_code, text)
            else string.format("Finished in %s", text)
        rusty.notify(summary, {
            level = if failed then "error" else "info",
            pane = ev.pane,
        })
    end
end)

local function clear_badge(tab: number)
    if badged[tab] then
        rusty.ui.tab.clear(tab)
        badged[tab] = nil
    end
end

rusty.on("tab_focused", function(ev)
    clear_badge(ev.tab)
end)

rusty.on("tab_closed", function(ev)
    badged[ev.tab] = nil
end)
