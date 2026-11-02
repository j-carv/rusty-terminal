-- Needs phase 2: rusty.pane.info, rusty.pane.process_name, rusty.path.basename, rusty.settings.get, rusty.str.truncate, rusty.tab.set_title, rusty.timer.after are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Tab titles: the running program while a command runs, otherwise the folder name.
-- A title set here overrides the title the program sets with OSC 0/2, until this mod clears it
-- (rusty.tab.set_title(tab, nil)).

local busy = {}     -- pane id -> true while a command runs
local pending = {}  -- pane id -> timer that reads the program name after the command starts

local function folder_name(cwd: string?): string?
    if cwd == nil then
        return nil
    end
    local trimmed = string.gsub(cwd, "[\\/]+$", "")
    return rusty.path.basename(trimmed)
end

local function apply(tab: number, title: string?)
    if title ~= nil then
        title = rusty.str.truncate(title, rusty.settings.get("max_length"), "…")
    end
    rusty.tab.set_title(tab, title)
end

local function cancel_pending(pane: number)
    if pending[pane] then
        pending[pane]:cancel()
        pending[pane] = nil
    end
end

rusty.on("command_started", function(ev)
    busy[ev.pane] = true
    cancel_pending(ev.pane)
    -- The program is not running yet when the shell sends OSC 133;C: look again shortly.
    pending[ev.pane] = rusty.timer.after(150, function()
        pending[ev.pane] = nil
        local info = rusty.pane.info(ev.pane)
        if info == nil then
            return
        end
        local program = rusty.pane.process_name(ev.pane)
        if program ~= nil then
            program = string.gsub(program, "%.exe$", "")
        end
        apply(ev.tab, program or folder_name(info.cwd))
    end)
end)

rusty.on("command_finished", function(ev)
    busy[ev.pane] = nil
    cancel_pending(ev.pane)
    local info = rusty.pane.info(ev.pane)
    if info then
        apply(ev.tab, folder_name(info.cwd))
    end
end)

rusty.on("cwd_changed", function(ev)
    if not busy[ev.pane] then
        apply(ev.tab, folder_name(ev.cwd))
    end
end)

rusty.on("pane_closed", function(ev)
    busy[ev.pane] = nil
    cancel_pending(ev.pane)
end)
