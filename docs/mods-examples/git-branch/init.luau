-- Needs phase 2: rusty.fs.find_up, rusty.fs.kind, rusty.fs.read, rusty.pane.info, rusty.path.join, rusty.settings.get, rusty.ui.status.remove, rusty.ui.status.segment are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Git branch segment for the focused pane.
-- Reads .git/HEAD inside the project folders (fs_read). Nothing is written.

local function branch_label(cwd: string): string?
    local git = rusty.fs.find_up(".git", cwd)
    if git == nil then
        return nil
    end
    if rusty.fs.kind(git) ~= "dir" then
        -- linked worktrees and submodules keep their HEAD outside the project folder
        return "worktree"
    end
    local head = rusty.fs.read(rusty.path.join(git, "HEAD"))
    if head == nil then
        return nil
    end
    local branch = string.match(head, "^ref: refs/heads/(.-)%s*$")
    if branch then
        return branch
    end
    local sha = string.match(head, "^(%x+)")
    if sha then
        return string.sub(sha, 1, rusty.settings.get("sha_length"))
    end
    return nil
end

local function refresh()
    local info = rusty.pane.info()
    local label = if info and info.cwd then branch_label(info.cwd) else nil
    if label == nil then
        rusty.ui.status.remove("git-branch")
        return
    end
    rusty.ui.status.segment{
        id = "git-branch",
        text = "⎇ " .. label,
        color = "accent",
        align = rusty.settings.get("position"),
    }
end

rusty.on("startup", refresh)
rusty.on("pane_focused", refresh)
rusty.on("tab_focused", refresh)
rusty.on("cwd_changed", refresh)
rusty.on("command_finished", refresh) -- `git checkout` changes HEAD
