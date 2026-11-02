-- Needs phase 2: rusty.keys.bind, rusty.settings.get, rusty.ui, rusty.ui.overlay.open, rusty.ui.palette.add are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Quick snippets: Ctrl+Alt+S (or the palette entry) opens a popup with a filterable list.
-- Enter types the chosen snippet into the focused pane. Typing is an action of the program
-- running in the pane, so this mod asks for the spawn permission.

local SNIPPETS = {
    { id = "git-status", label = "git status -sb", text = "git status -sb" },
    { id = "git-log", label = "git log --oneline -20", text = "git log --oneline -20" },
    { id = "cargo-test", label = "cargo test", text = "cargo test" },
    { id = "dir-hidden", label = "List hidden files", text = "Get-ChildItem -Force" },
    { id = "ps-version", label = "PowerShell version", text = "$PSVersionTable" },
    { id = "clear", label = "Clear screen", text = "Clear-Host" },
}

local overlay = nil
local focused_pane = nil -- from pane_focused: where send_text types
rusty.on("pane_focused", function(ev) focused_pane = ev.pane end)
local filter = ""

local function find_snippet(id: string)
    for _, s in SNIPPETS do
        if s.id == id then
            return s
        end
    end
    return nil
end

local function visible_items()
    local items = {}
    local needle = string.lower(filter)
    for _, s in SNIPPETS do
        if needle == "" or string.find(string.lower(s.label), needle, 1, true) then
            table.insert(items, { id = s.id, label = s.label, detail = s.text })
        end
    end
    return items
end

local function root()
    local ui = rusty.ui
    return ui.Column{
        gap = 1,
        children = {
            ui.Input{ id = "filter", placeholder = "Filter snippets" },
            ui.List{ id = "list", items = visible_items(), height = 8 },
        },
    }
end

local function handle(ev)
    if ev.type == "change" and ev.id == "filter" then
        filter = ev.value
        overlay:set(root())
    elseif ev.type == "activate" and ev.id == "list" then
        local snippet = find_snippet(ev.value)
        overlay:close()
        if snippet then
            local text = snippet.text
            if rusty.settings.get("press_enter") then
                text = text .. "\n" -- a newline is sent as Enter
            end
            if focused_pane then
                rusty.pane.send_text(text, focused_pane)
            end
        end
    elseif ev.type == "close" then
        overlay = nil
        filter = ""
    end
end

local function open()
    if overlay ~= nil then
        return
    end
    overlay = rusty.ui.overlay.open{
        id = "snippets",
        title = "Snippets",
        width = 60,
        height = 14,
        root = root(),
        on_event = handle,
    }
end

rusty.keys.bind("ctrl+alt+s", open)

rusty.ui.palette.add{
    id = "open-snippets",
    title = "Open snippets",
    keywords = "snippet type insert",
    run = open,
}
