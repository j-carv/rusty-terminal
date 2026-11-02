-- Needs phase 2: rusty.clipboard.set, rusty.pane.last_output, rusty.ui.palette.add, rusty.notify(text, opts) are not registered yet (docs/MODS.md, 9.0). The file compiles;
-- calls to them fail when they run.
-- Palette entry: copies the output of the last command, without blank lines at its edges.
-- The built-in copy_last_output action copies the output as it is; this one trims it and
-- reports how many lines it copied.

local function trim_blank_edges(text: string): string
    local lines = {}
    for line in string.gmatch(text .. "\n", "(.-)\r?\n") do
        table.insert(lines, line)
    end
    local first, last = 1, #lines
    while first <= last and string.match(lines[first], "^%s*$") do
        first += 1
    end
    while last >= first and string.match(lines[last], "^%s*$") do
        last -= 1
    end
    return table.concat(lines, "\n", first, last)
end

rusty.ui.palette.add{
    id = "copy-last-output",
    title = "Copy last command output (trimmed)",
    keywords = "copy output clipboard",
    run = function()
        local output = rusty.pane.last_output()
        if output == nil then
            rusty.notify("No finished command in this pane yet.", { level = "warn" })
            return
        end
        local text = trim_blank_edges(output)
        if text == "" then
            rusty.notify("The last command printed nothing.")
            return
        end
        if rusty.clipboard.set(text) then
            local _, newlines = string.gsub(text, "\n", "")
            rusty.notify("Copied " .. (newlines + 1) .. " lines.")
        else
            rusty.notify("The clipboard is not available.", { level = "error" })
        end
    end,
}
