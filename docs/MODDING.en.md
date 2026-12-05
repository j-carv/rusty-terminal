[Português](MODDING.md) · **English**

<div align="center">

# Luau mods for Rusty

**Getting-started guide**: write, test and share a mod in an afternoon.

[First mod](#2-your-first-mod-in-5-minutes) · [mod.ini](#3-modini-reference) · [Events](#4-lifecycle-and-events) · [API](#5-api-cheat-sheet) · [Luau](#6-luau-for-people-coming-from-other-languages) · [Safety](#7-permissions-limits-and-safety) · [Troubleshooting](#8-debugging-and-troubleshooting) · [Recipes](#9-recipes-and-examples) · [Roadmap](#10-roadmap-and-how-to-request-a-function) · [Sharing](#11-sharing-a-mod)

</div>

> [!IMPORTANT]
> **Status of this version.** The engine (Luau 0.745 in `rusty-luau.dll`), the mod host and the API on this page are
> already in the code and are tested under Wine. They are wired into the window: `[mods] enabled` in `rusty.conf`,
> sending events, running what mods ask for and hot reload all work. The interface side (status bar, popups, palette)
> and some functions are still missing, marked `phase 2b`. The **Status** columns say what is already true.

| Status | Meaning |
| --- | --- |
| `works today` | It is in this version's host, wired into the window and covered by tests. |
| `phase 2b` | Planned. Not in the code yet. |

> [!NOTE]
> The full technical reference (the contract, with every decision and open question) is in
> [docs/MODS.md](MODS.md), in Portuguese. This page is the path for someone who only wants to write a mod.

---

## 1. What mods are

A **mod** is a folder with two files (and, optionally, more `.luau` files) that Rusty runs when something happens:
a tab opens, a command finishes, a key is pressed. The mod responds by calling the **API** `rusty.*`: write to the
log, store data, ask for a built-in action, show a notification, type text into a pane.

```text
%APPDATA%\Rusty\mods\
  hello\
    mod.ini        metadata and permissions
    init.luau      the code, loaded first
    helpers.luau   optional: require("helpers")
```

### What a mod can do

- **React to events**: open and close tabs, change focus, a pane's current directory, the end of a command, a pane's
  size, keys, selection, title changes.
- **Keep data** between sessions (`rusty.store`), in a file of its own.
- **Ask for built-in actions** (`rusty.action("new_tab")`, `split_vertical`, `search`...).
- **Show notifications** (`rusty.notify`) and **write its own log** (`rusty.log`).
- **Type text into a pane** (`rusty.pane.send_text`), with the `spawn` permission.

### What a mod cannot do

- **Use the network.** There are no sockets, HTTP or DNS. A mod cannot send anything out.
- **Use the dangerous Lua libraries**: `io`, `os`, `debug`, `package`, `load`, `loadstring`, `dofile`, `loadfile`.
  They do not exist or are empty (see section [6.4](#64-sandbox-whats-missing-and-what-require-does)).
- **Read or write files** outside the mod's folder. Reading project files (`fs_read`) does not exist yet (phase 2b).
- **Touch the bytes a program sends or receives** in a pane, or intercept the ConPTY.
- **Draw pixels**, create native windows or hide parts of Rusty's interface.
- **Run without being asked.** There are no timers unless the mod creates one (`rusty.timer.*`, phase 2b). Even then,
  the project rule is that no timer runs while the window is idle and unfocused.

> [!WARNING]
> **A mod is code you installed.** The limits above prevent common mistakes and abuse, but they do not replace trust
> in the source. A mod with `spawn` can run programs with your privileges, and those programs can use the network.
> Read [section 7](#7-permissions-limits-and-safety) before installing anything from someone else.

---

## 2. Your first mod in 5 minutes

This mod writes a line to the log when you open a tab, counts tabs (the count survives a restart) and shows a
notification every ten tabs. The code is ready in [`docs/mods-template/hello/`](mods-template/hello/). Copy its two files and follow the steps.

### Step 1. Create the mod folder

Open `%APPDATA%\Rusty\mods\` (paste the path into the Explorer address bar). If the folder does not exist, create it.
Inside it, create `hello\`. **The folder name is the mod name**, and it must equal the `name` field in `mod.ini`.

### Step 2. Copy the two files

Copy [`docs/mods-template/hello/mod.ini`](mods-template/hello/mod.ini) and
[`docs/mods-template/hello/init.luau`](mods-template/hello/init.luau) into `%APPDATA%\Rusty\mods\hello\`. The `mod.ini`
is this:

```ini
name = hello
version = 1.0.0
author = Rusty docs
description = Logs each new tab, counts them, and notifies every tenth one.
main = init.luau
api = 1
```

And the `init.luau` starts like this (the full file, with comments, is in the template):

```lua
local info = rusty.mod.info()
rusty.log("loaded " .. info.name .. " " .. info.version .. ", api " .. rusty.api.version())

rusty.on("tab_opened", function(ev)
    local count = (rusty.store.get("tabs") or 0) + 1
    rusty.store.set("tabs", count)
    rusty.log("tab " .. ev.tab .. " opened, " .. count .. " in total")

    if count % 10 == 0 then
        rusty.notify(count .. " tabs opened so far")
    end
end)
```

### Step 3. Enable the mod in `rusty.conf`

Open `rusty.conf` (`%APPDATA%\Rusty\rusty.conf`; `rusty-config` edits that file too) and add:

```ini
# rusty.conf
[mods]
enabled = hello
```

Several mods: `enabled = hello, clock, quick-snippets`. The order of the list is the order in which mods receive events.

### Step 4. See the result

Open a new tab. Open Rusty's log:

```text
%LOCALAPPDATA%\Rusty\mods.log
```

You should see lines like these (the format is `name [level] text`):

```text
hello [info] loaded hello 1.0.0, api 1
hello [info] startup: 0 tabs counted so far
hello [info] tab 1 opened, 1 in total
```

Open nine more tabs: on the tenth, Rusty shows "hello: 10 tabs opened so far". The count is kept in
`%LOCALAPPDATA%\Rusty\mod-data\hello\store.txt`, so a restart picks up where it left off.

> [!NOTE]
> In the window, the notification is a taskbar alert (Rusty has no notification popup) and a line on stderr. The log
> line always appears.

### Step 5. Edit and see the reload

Open `init.luau` in your editor, change `"loaded "` to `"hi, "` and save. With Rusty open, the mod reloads and the next
log line uses the new text. The rule a reload follows (decision D8 in the [technical reference](MODS.md)) is that a
syntax error **keeps the previous version running** and shows the message.

> [!NOTE]
> Hot reload works in the window, which watches the mod's folder. Changes in subfolders (such as `lib\`) do not
> trigger a reload: save `init.luau`.

### Step 6. Test without a window

You can test a mod without opening the terminal: `tests/mods_host.rs` loads mods from a temporary folder with the real
engine (`rusty-luau.dll`), fires events and checks what the host recorded. That is the way to test your own mod, and it
is what `scripts/verify.sh` (or `.\verify.ps1` on Windows) runs in the gate.

---

## 3. `mod.ini` reference

`mod.ini` says who the mod is, which file starts it, which API version it needs and what it may do. The syntax is the
same as `rusty.conf`: `key = value`, comments with `#` or `;` at the start of a line, and values as plain text or in
quotes (`"..."`). **A value with no text at all (`key =`) is an error.** To leave it empty, omit the line or write
`key = ""`.

| Key | Required | Default | Rule |
| --- | --- | --- | --- |
| `name` | yes | | 1 to 48 bytes, equal to the folder name. Recommended: lowercase letters, digits and hyphens. |
| `version` | yes | | one to three numbers separated by dots, such as `1.2.0`. |
| `author` | no | empty | up to 64 bytes. |
| `description` | no | empty | up to 200 bytes. Avoid `#` and `;` (they start a comment). |
| `main` | yes | | a path relative to the folder, ending in `.luau`, with `/` and without `..`. Usually `init.luau`. |
| `api` | yes | | must be `1`. A larger value is an error (see [section 11](#11-sharing-a-mod)). |
| `permissions` | no | none | comma-separated list: `clipboard`, `fs_read`, `spawn`, `pane_text`. |
| `memory_mb` | no | `8` | 1 to 64: the maximum memory of the mod's VM. |
| `time_ms` | no | `20` | 1 to 200: the maximum time of **each** call into your code. |

A complete example with the optional keys written out:

```ini
name = git-watch
version = 0.3.1
author = Ana
description = Shows the git branch in the log when a folder changes.
main = init.luau
api = 1
permissions = fs_read, spawn
memory_mb = 8
time_ms = 20
```

### Permissions

| Permission | Unlocks today | Unlocks in phase 2b | Notes |
| --- | --- | --- | --- |
| `clipboard` | the `copy`, `copy_last_output` and `paste` actions (`rusty.action`); `rusty.clipboard.get` and `set` | nothing yet | one permission covers both reading and writing. |
| `fs_read` | nothing yet | `rusty.fs.*` and `rusty.open_url` for `file:` links | without `fs_read`, the function fails when called. |
| `spawn` | `rusty.pane.send_text`, `rusty.tab.open`, `rusty.pane.split`; the `new_tab*` and `split_*` actions | `rusty.spawn` | typing into a shell runs commands. It is treated as "execute". |
| `pane_text` | `rusty.pane.text`, `last_output`, `selection` | the `output_line` event | the mod starts reading what appears in panes. |

A missing permission is a **runtime error** that names it, for example `permission 'spawn' was not granted`. The check
runs on every call, so a mod does not gain a permission just because it was written with one in mind.

### Mod settings (`[setting.<key>]`)

Each `[setting.<key>]` section declares one setting of the mod. It works today: the host reads the sections, and the
mod reads the value with `rusty.settings.get(key)`. The Mods screen in `rusty-config` is still phase 2b; for now the
user changes the value in `[mods.<name>]` in `rusty.conf`.

```ini
[setting.format]
type = choice
default = 24h
options = 24h, 12h
label = Time format
description = 24-hour or 12-hour clock.
```

- Types: `bool`, `int`, `float`, `text`, `color` and `choice`. Each section needs `label`, `description`, `type` and
  `default`. `int` and `float` accept `min` and `max`; `text` accepts `max_length`; `choice` requires `options`, and
  the `default` must be in the list.
- Values come from `[mods.<name>]` in `rusty.conf`. A value that is out of range or of the wrong type falls back to
  the `default`, and the user is told. An undeclared key in `rusty.settings.get` is a Lua error.
- In `mod.ini`, an unquoted value can be a colour (`default = #e8743b`). A trailing comment needs a space before the
  `#` or the `;`.

### `mod.ini` errors: what you see

A `mod.ini` with an error disables only that mod. The others keep running. The error goes to the log, with the line
and the reason. Each block below is a complete file with one error. The first line says the error Rusty shows.

**Misspelled key:**

```ini
# expect-error: unknown key `nmae`
name = hello
nmae = hello
version = 1.0.0
main = init.luau
api = 1
```

In the log:

```text
hello [host] disabled: mod.ini line 3: unknown key `nmae`
```

**Missing required key:**

```ini
# expect-error: missing required key `api`
name = hello
version = 1.0.0
main = init.luau
```

In the log:

```text
hello [host] disabled: mod.ini: missing required key `api`
```

**Unknown permission:**

```ini
# expect-error: unknown permission `spawnn`
name = hello
version = 1.0.0
main = init.luau
api = 1
permissions = clipboard, spawnn
```

**Empty value** (the most common error when copying the older specification):

```ini
# expect-error: missing value
name = hello
version = 1.0.0
main = init.luau
api = 1
permissions =
```

**Limit out of range:**

```ini
# expect-error: `time_ms` must be from 1 to 200
name = hello
version = 1.0.0
main = init.luau
api = 1
time_ms = 500
```

**API version this Rusty does not know:**

```ini
# expect-error: unsupported api 2
name = hello
version = 1.0.0
main = init.luau
api = 2
```

**A section that is not `[setting.<key>]`:**

```ini
# expect-error: the only sections of mod.ini are [setting.<key>]
name = hello
version = 1.0.0
main = init.luau
api = 1

[format]
type = choice
```

> [!TIP]
> When a file has several errors, the log shows all of them, separated by `;`. A mod is also disabled when its folder
> does not match `name`: the log says `mod.ini says other, but the folder is hello`, with the real names.

---

## 4. Lifecycle and events

### 4.1 From file to execution

1. **Read and validate `mod.ini`.** On error, the mod is disabled with the line and the reason.
2. **Create a VM of its own** for the mod, with the `memory_mb` limit.
3. **Register the API**, then **lock** the standard library and the API. From then on, a mod cannot replace `rusty.log`
   with something else.
4. **Run `main`** (`init.luau`) with the `time_ms` limit. Any error here disables the mod at once.
5. **Fire `startup`.** This is the moment to read the store and to subscribe to events.

Each mod is **one VM**. It cannot see another mod's variables.

### 4.2 How an event arrives

`rusty.on(event, fn)` registers a function, and it receives **one table** `ev` with the fields in the table below. A
field that does not exist is `nil`. Ignore fields you do not know: future versions may add fields.

```lua
rusty.on("command_finished", function(ev)
    if ev.exit_code ~= nil and ev.exit_code ~= 0 then
        rusty.log("failed in pane " .. ev.pane, "warn")
    end
end)
```

A `key` handler can **swallow** the key: return the string `"consume"`. Any other return lets the key through.

### 4.3 Events and fields

The fields are the ones the host sends **in this version**. The notes say what comes later.

| Event | When it fires | Fields in `ev` | Status | Notes |
| --- | --- | --- | --- | --- |
| `startup` | after loading, and after each reload | none | `works today` | |
| `shutdown` | when the mod unloads or Rusty closes | none | `works today` | no guarantee it finishes |
| `tab_opened` | a tab is created | `tab: number` | `works today` | `profile`, `cwd`: phase 2b |
| `tab_closed` | a tab is closed | `tab: number` | `works today` | |
| `tab_focused` | the active tab changes | `tab: number` | `works today` | `previous`: phase 2b |
| `pane_opened` | a pane is created (tab or split) | `pane: number`, `tab: number` | `works today` | `cwd`: phase 2b |
| `pane_closed` | a pane is closed | `pane: number`, `tab: number` | `works today` | |
| `pane_focused` | the focused pane changes | `pane: number`, `tab: number` | `works today` | |
| `resize` | the pane's size in cells changes | `pane: number`, `cols: number`, `rows: number` | `works today` | `tab`: phase 2b |
| `title_changed` | the pane's title changes (OSC 0 or 2) | `pane: number`, `title: string` | `works today` | |
| `bell` | the program emits BEL | `pane: number` | `works today` | |
| `cwd_changed` | the shell reports the directory (OSC 7 or 9;9) | `pane: number`, `cwd: string` | `works today` | |
| `command_started` | the command started (OSC 133;C) | `pane: number` | `works today` | |
| `command_finished` | the command finished (OSC 133;D) | `pane: number`, `duration_ms: number`, `exit_code: number` (absent if the shell did not report it) | `works today` | `tab`: phase 2b |
| `key` | a key was pressed, before shortcuts | `pane: number`, `key: string`, `ctrl`, `alt`, `shift: boolean` | `works today` | `repeat`, `text`: phase 2b; `consume` swallows the key |
| `selection_changed` | the selection starts or ends | `pane: number`, `active: boolean` | `works today` | `chars`: phase 2b |
| `config_reloaded` | `rusty.conf` was reloaded | none | `works today` | `changed`: phase 2b |
| `output_line` | a new output line from a pane | `pane`, `text` | `phase 2b` | needs `pane_text`; not delivered yet |

> [!NOTE]
> **Key names** in `key` are the names used in `[keys]` of `rusty.conf`: `a`, `1`, `f12`, `up`, `enter`, `escape`,
> `pageup`, `plus`... Only presses exist: there is no key-release event.

### 4.4 When a mod leaves

| Cause | What happens |
| --- | --- |
| You removed its name from `[mods] enabled` | `shutdown` runs, the store is saved, the VM is destroyed. |
| You saved a file in the mod (reload) | the new version loads; if it fails, the previous one keeps running. |
| You closed Rusty | `shutdown` of each mod, in reverse load order, and the store is saved. |
| The mod broke a limit (see [section 7](#7-permissions-limits-and-safety)) | disabled, **without** `shutdown` (the VM may be inconsistent); it appears in the log. |

---

## 5. API cheat sheet

Everything here is **the API this host registers**, plus what is planned. The names are exact; the types are in the
[technical reference](MODS.md) (section 9). When a function does not exist, using it is a runtime error, such as
`attempt to index nil with 'open'` (for `rusty.tab.open`) or `attempt to call a nil value`.

> [!IMPORTANT]
> Only the rows marked `works today` exist today. The others are listed so you know what is coming, and calling them
> fails. A mod written for `api = 1` keeps working when they arrive.
>
> Each call returns **one** value. Where the specification says `nil, "reason"` (`tab.open`, `pane.split`,
> `open_url`), the failure is a Lua error with the reason in the message: use `pcall` to handle it. The tab and pane
> functions act immediately and return their result (for example, the new tab's number). The events they cause
> (`tab_opened`, `pane_focused`...) are delivered after the current handler returns.
>
> `rusty.status.set` appears in appendix C of the specification, as an example of the engine's internal ABI. It is not an API function.

### 5.1 Core

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.on(event, fn)` | subscribes `fn` to an event; returns the subscription id | `works today` | unknown event or missing permission: error. Up to 256 per mod. |
| `rusty.off(id)` | removes a subscription | `works today` | `false` if the id does not exist |
| `rusty.log(text, level?)` | writes to `mods.log`; level `info` (default), `warn` or `error` | `works today` | another level is an error. Up to 100 lines per second. `rusty.log.warn` and `rusty.log.error` do not exist: use the second argument. |
| `print(...)`, `warn(...)` | the same as `rusty.log` at levels `info` and `warn` | `works today` | they are Luau globals |
| `require(name)` | loads `name.luau` from the mod folder, once | `works today` | no `..`, no absolute path. See [6.4](#64-sandbox-whats-missing-and-what-require-does). |
| `rusty.api.version()` | the API version (`1`) | `works today` | |
| `rusty.mod.info()` | table with `name`, `version`, `dir` and `api` | `works today` | |
| `rusty.mod.name`, `rusty.mod.version`, `rusty.mod.dir`, `rusty.mod.api` | direct fields, no parentheses | `phase 2b` | today use `rusty.mod.info()` |
| `rusty.version` | the Rusty version, as text | `phase 2b` | |
| `rusty.api.has(path)` | tells whether a feature exists in this version, such as `rusty.api.has("rusty.tab.open")` | `works today` | returns a boolean |

### 5.2 Store (mod data)

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.store.get(key)` | reads text, a number, a boolean or `nil` | `works today` | |
| `rusty.store.set(key, value)` | writes; `true`, or `false` when full | `works today` | values: text, number or boolean. **Tables are not supported yet** (error). Up to 256 keys, 64 KB in total, keys up to 64 bytes (an invalid key is an error). |
| `rusty.store.delete(key)` | removes; `true` if something was removed | `works today` | |
| `rusty.store.keys()` | list of keys | `works today` | |

The data lives in `%LOCALAPPDATA%\Rusty\mod-data\<name>\store.txt`, as text. It is saved when the mod unloads and,
in the window, at the end of each round of events.

### 5.3 Actions, notifications and panes

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.action(name)` | asks for a built-in action (listed in [appendix A of the spec](MODS.md#apêndice-a-ações-nativas-para-rustyactionname)) | `works today` | the host checks the permission and queues it. An unknown name is not an error here; the window refuses it. `new_tab*` and `split_*` need `spawn`; `copy*` and `paste` need `clipboard`. |
| `rusty.notify(text)` | notification "name: text"; at most one per second | `works today` | up to 512 bytes in total. Empty text is not refused (it shows only the name). In the window: a taskbar alert and a log line. `notify` with options is still `phase 2b`. |
| `rusty.pane.send_text(text, pane?)` | types `text` into the pane | `works today` | needs `spawn`. Without `pane`, the focused pane. Up to 64 KB. Use `"\r"` for Enter. |
| `rusty.pane.split(direction, opts?)` | splits the pane (`"vertical"` or `"horizontal"`; `pane`, `profile`, `cwd`) | `works today` | needs `spawn`. Returns the new pane's number. No room, or a start failure: Lua error. |
| `rusty.pane.close(pane?)`, `rusty.pane.focus(pane)`, `rusty.pane.focused()` | close, focus and report a pane | `works today` | `false` when the pane does not exist. Focusing brings its tab to the front. |
| `rusty.pane.list(tab?)`, `rusty.pane.info(pane?)` | list of panes (without `tab`, the active tab) and data about one pane | `works today` | `info` returns `id`, `tab`, `cwd`, `title`, `cols`, `rows`, `visible`, or nil |
| `rusty.pane.process_name(pane?)` | name of the program in front of the shell | `phase 2b` | |
| `rusty.pane.text(pane?, opts?)`, `rusty.pane.last_output(pane?)`, `rusty.pane.selection(pane?)` | read a pane's text | `works today` | needs `pane_text`. `text`: the screen plus `lines` lines of history (up to 5000). `last_output`: up to 1 MB (the end). |

### 5.4 Tabs

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.tab.open(opts?)` | opens a tab, with optional `profile`, `cwd` and `title` | `works today` | needs `spawn`. Returns the tab number. Unknown profile or a start failure: Lua error. |
| `rusty.tab.close(tab)`, `rusty.tab.focus(tab)` | close and focus a tab | `works today` | `false` when the tab does not exist. Closing the last tab closes the window. |
| `rusty.tab.set_title(tab, title?)` | pins the title (`nil` gives it back to the program) | `works today` | up to 256 characters |
| `rusty.tab.list()`, `rusty.tab.focused()` | list of tabs and the active tab | `works today` | each item has `id`, `title`, `cwd`, `pane`, `focused` |

### 5.5 Environment, processes, files and clipboard

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.time.now()`, `rusty.time.format(fmt, t?)` | local time and `strftime`-style formatting | `works today` | `now` returns `year`, `month`, `day`, `hour`, `min`, `sec`, `wday` (1 = Sunday), `yday`, `unix`. `format`: up to 256 bytes. |
| `rusty.os.name()`, `rusty.os.home()`, `rusty.os.cwd()` | system, home folder and the focused pane's directory | `works today` | `os.name` is a **function** and returns `"windows"`. `os.cwd()` can be nil. |
| `rusty.env(name)` | an environment variable of Rusty | `works today` | names with `TOKEN`, `SECRET`, `PASSWORD`, `KEY` etc. return `nil` |
| `rusty.spawn(program, args, opts)` | runs a program, without a shell, and calls `on_done` | `phase 2b` | needs `spawn`; runs code with your privileges |
| `rusty.fs.read(path)`, `rusty.fs.kind(path)`, `rusty.fs.find_up(name, from?)` | read a file, tell file from folder, search upwards | `phase 2b` | needs `fs_read`; only inside the mod folder and the panes' projects |
| `rusty.path.join(...)`, `rusty.path.basename(path)`, `rusty.path.dirname(path)` | paths with `\` | `works today` | text only; they do not touch the disk |
| `rusty.clipboard.get()`, `rusty.clipboard.set(text)` | the clipboard | `works today` | need `clipboard`. `set` takes up to 1 MB; more is an error. |
| `rusty.open_url(url)` | opens `http`, `https`, `file` or `mailto` | `works today` | only inside a `key` event handler (a user gesture); elsewhere it is a Lua error |
| `rusty.search.open(query?)` | opens the focused pane's search | `works today` | |
| `rusty.search.close()` | closes the pane's search | `phase 2b` | |

### 5.6 Interface

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.ui.status.segment(opts)`, `rusty.ui.status.remove(id)` | a segment in the status bar | `phase 2b` | the status bar does not exist yet |
| `rusty.ui.tab.decorate(tab, opts)`, `rusty.ui.tab.clear(tab)` | colour, icon and badge on a tab | `phase 2b` | |
| `rusty.ui.palette.add(opts)`, `rusty.ui.palette.remove(id)` | an item in the command palette | `phase 2b` | the palette does not exist yet |
| `rusty.ui.context_menu.add(opts)`, `rusty.ui.context_menu.remove(id)` | an item in the context menu | `phase 2b` | |
| `rusty.ui.highlight.add(opts)`, `rusty.ui.highlight.remove(id)` | highlights text by regular expression | `phase 2b` | |
| `rusty.ui.glyph.replace(opts)`, `rusty.ui.glyph.restore(from)` | changes how one character is drawn | `phase 2b` | only the drawing; copying keeps the original |
| `rusty.ui.overlay.open(opts)` | a popup with title, widgets and events | `phase 2b` | one overlay at a time in the process |
| `Overlay:set(root)`, `Overlay:close()` | replace the tree or close the popup | `phase 2b` | |
| `rusty.ui.Text{}`, `rusty.ui.Row{}`, `rusty.ui.Column{}`, `rusty.ui.List{}`, `rusty.ui.Input{}`, `rusty.ui.Progress{}`, `rusty.ui.Spacer{}` | widgets for a popup | `phase 2b` | |

### 5.7 Configuration, themes and keys

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.config.get(key)` | reads a `rusty.conf` key (except `[keys]` and profiles) | `phase 2b` | a missing key is an error; read-only |
| `rusty.settings.get(key)` | reads one of the mod's own settings | `works today` | the value from `[mods.<name>]` in `rusty.conf`, or the `default` from `mod.ini`; an undeclared key is an error |
| `rusty.theme.register(name, colors)`, `rusty.theme.set(name)`, `rusty.theme.current()` | register and switch themes | `phase 2b` | exactly 16 ANSI colours |
| `rusty.keys.bind(chord, fn)`, `rusty.keys.unbind(chord)` | a mod's shortcut | `phase 2b` | refused if the user's `[keys]` already uses the shortcut |

### 5.8 Timers, regex and text

| Function | What it does | Status | Notes |
| --- | --- | --- | --- |
| `rusty.timer.every(ms, fn, opts?)`, `rusty.timer.after(ms, fn, opts?)`, `Timer:cancel()` | opt-in timers | `phase 2b` | they pause while the window is unfocused; `every` has a 250 ms minimum |
| `rusty.regex.compile(pattern, opts?)` | regular expressions with no backtracking | `phase 2b` | syntax in appendix B of the spec |
| `rusty.str.width(text)`, `rusty.str.truncate(text, cells, ellipsis?)` | width in cells and truncation | `works today` | wide characters count as 2 |

---

## 6. Luau for people coming from other languages

Luau is Roblox's Lua, with optional types and a few conveniences. A mod is ordinary Luau code, with the `rusty.*` API
available as a global table. If you have written Lua, skip to [6.4](#64-sandbox-whats-missing-and-what-require-does).
The official reference is the [Luau documentation](https://luau.org/); the language itself (syntax, tables,
metatables) is in the [Lua 5.1 manual](https://www.lua.org/manual/5.1/), which Luau follows closely.

### 6.1 Values and tables

Lua has few types: `nil`, `boolean`, `number` (one type for integers and decimals), `string`, `table`, `function`. A
**table** works as both a list and a dictionary. List indexes start at `1`:

```lua
local tabs = 3
local name = "hello"
local ready = true
local nothing = nil

local colors = { "red", "green", "blue" }   -- list: indexes start at 1
local tab = { id = 7, title = "build" }      -- dictionary: named fields

print(#colors, colors[1], tab.title)          -- 3  red  build
```

### 6.2 Functions and closures

A function is a value. A function created inside another one **keeps** the variables it uses (it is a *closure*):

```lua
local function counter()
    local n = 0
    return function()
        n = n + 1
        return n
    end
end

local next_id = counter()
print(next_id(), next_id())   -- 1  2
```

Event handlers are closures like this: they can keep state between calls, as long as the mod is alive.

### 6.3 Errors and `pcall`

An error (`error("...")`, or an invalid call into the API) interrupts the function. `pcall` runs a function and returns
`false` with the message, instead of letting the error propagate:

```lua
local ok, err = pcall(function()
    error("something went wrong")
end)
print(ok, err)   -- false  [string "init.luau"]:2: something went wrong
```

Use `pcall` around code that can fail for an outside reason. An **unhandled** error inside a handler counts toward
disabling the mod (see [section 7](#7-permissions-limits-and-safety)).

### 6.4 Sandbox: what's missing and what `require` does

**Do not exist** in this engine: `io`, `package`, `load`, `loadstring`, `dofile`, `loadfile`, `task` (from Roblox).
**Empty (`nil`)**: `os` and `debug`. Using them gives an error such as `attempt to index nil with 'time'` (for
`os.time()`), and `load("x")` gives `attempt to call a nil value`.

**Available**: `math`, `string`, `table`, `utf8`, `bit32`, `buffer`, `coroutine`, `pcall`, `xpcall`, `pairs`, `ipairs`,
`select`, `typeof`, `tostring`, `tonumber`, and the `rusty.*` API.

> [!WARNING]
> Two things exist **but are not part of the contract**: `getfenv` and `setfenv` (the specification asks for them to
> be removed) and a `util` table that the engine creates, with `clamp`, `trim` and `split`. Do not depend on them: they
> may disappear in a future version. Use `string` and `table`, which are part of Luau.

**String patterns** are Lua patterns, not regular expressions. For regular expressions, the API will have
`rusty.regex` (phase 2b, does not exist yet):

```lua
local line = "  ready: 3 tabs  "
local trimmed = string.match(line, "^%s*(.-)%s*$")          -- "ready: 3 tabs"
local label, count = string.match(trimmed, "(%a+): (%d+)")
print(label, tonumber(count) + 1)                            -- ready  4

for word in string.gmatch("one two three", "%a+") do
    print(word)
end
```

**Optional types** are annotations that Luau accepts; the engine ignores types at run time:

```lua
local function add(a: number, b: number): number
    return a + b
end
local total: number = add(2, 3)

local count = 0
count += 1                                    -- compound assignment, as in other languages

local hour = 14
local label = if hour < 12 then "morning" else "afternoon"
print(total, count, label)
```

**`require`** loads another file from the mod folder. It works like a simple `import`:

```text
hello\
  init.luau      require("helpers")  and  require("lib/parse")
  helpers.luau   return { greet = function(n) return "hi " .. n end }
  lib\
    parse.luau   return { ... }
```

Rules of Rusty's `require`: the name becomes `name.luau` inside the mod folder; subfolders are accepted with `/`
(`lib/parse`); `..`, absolute paths and backslashes are refused; each module runs **once** per VM and its result is
cached. A file that does not exist is an error that names it.

```lua
local ok, helpers = pcall(require, "helpers")
print(ok)   -- false, if helpers.luau does not exist: the mod keeps running
```

---

## 7. Permissions, limits and safety

### 7.1 The model

A mod is **an isolated VM**, with three kinds of protection:

1. **Isolation.** One VM per mod, with no shared state. A mod cannot see another mod's store.
2. **Limits.** Memory per VM, time per call, the size of each input and output, the number of notifications, log lines
   and subscriptions.
3. **Permissions.** Declared in `mod.ini` and checked on every call. Without the permission, the call is an error.

A mod does **not** have network access, does not list folders, does not write files (except its own store, through
the API), does not load DLLs and does not call Win32.

### 7.2 Limits

| Limit | Default | Maximum | What happens when it is passed |
| --- | --- | --- | --- |
| VM memory | 8 MB (`memory_mb`) | 64 MB | mod disabled, with `reached its memory limit` |
| Time per call | 20 ms (`time_ms`) | 200 ms | mod disabled, with `ran past its time budget of 20 ms` |
| Runtime errors | 5 in 60 seconds | | mod disabled, with `too many errors, the last: ...` |
| Code (`init.luau` and each `require`) | | 256 KB per file | error |
| Notifications | | 1 per second per mod | extra ones return `false` |
| Log lines | | 100 per second per mod | the extra ones vanish, with no warning |
| Queued actions | | 64 | `rusty.action` returns `false` |
| Store | | 256 keys, 64 KB | `rusty.store.set` returns `false` |

### 7.3 What happens when a mod misbehaves

| What happened | What Rusty does | What you see |
| --- | --- | --- |
| Syntax error when loading | mod disabled | `syntax error: init.luau:N: ...` in the log |
| Error while loading (top-level code) | mod disabled | the error message, in the log |
| A handler breaks | the call fails, the error goes to the log, the mod keeps running | `hello [error] ...` |
| Five errors in 60 seconds | mod disabled | `too many errors, the last: ...` |
| Infinite loop or code that is too slow | the call is cut off, mod disabled | `ran past its time budget` |
| Too much memory | mod disabled | `reached its memory limit` |
| Missing permission | error on the call (or disabled, if it is at the top level) | `permission 'spawn' was not granted` |

A disabled mod **does not** lose its store. To run it again, fix the cause and save a file in the mod (or restart
Rusty).

### 7.4 Permissions that need attention

- **`spawn`**: typing into a shell runs commands. `rusty.pane.send_text` with `spawn` is as dangerous as a shortcut
  that runs a program. Read `init.luau` before installing.
- **`pane_text`**: the mod starts reading everything that appears in panes, including passwords shown on
  screen.
- **`clipboard`**: copies and pastes. A mod can read what you copied, passwords included.

---

## 8. Debugging and troubleshooting

### 8.1 Where the logs are

| File | What is in it |
| --- | --- |
| `%LOCALAPPDATA%\Rusty\mods.log` | everything a mod writes with `rusty.log`/`print`, runtime errors (`[error]`) and the reason for each disabling (`[host]`). |
| `%LOCALAPPDATA%\Rusty\mod-data\<name>\store.txt` | the mod's store, as text. |
| `%LOCALAPPDATA%\Rusty\crash.log` | crashes of Rusty itself. |

Each line has the format `name [level] text`. Levels: `info`, `warn`, `error`, and `host` (the host decided something
about the mod, such as disabling it).

```text
hello [info] loaded hello 1.0.0, api 1
hello [error] [string "init.luau"]:4: attempt to index nil with 'name'
hello [host] disabled: too many errors, the last: [string "init.luau"]:4: attempt to index nil with 'name'
```

`[string "init.luau"]:4:` is the file and the line, as Luau reports them. That error, with `'name'`, comes from code like
`ev.profile.name`: `profile` is not in the `tab_opened` event in this version, so `ev.profile` is `nil`. Check the fields
in [section 4.3](#43-events-and-fields).

> [!NOTE]
> In the window, the actions a mod asks for (and the refused ones) appear on
> stderr, with the prefix `rterm: mods:`, and `RTERM_MODS_LOG=1` shows each request. The release build uses the GUI
> subsystem, so stderr does not appear in a console; redirect it (`rterm.exe 2> output.txt`) or use `mods.log`.

### 8.2 Checklist

1. **The mod does nothing.**
   - Is the folder named exactly like the `name` in `mod.ini`? (`mod.ini says ... but the folder is ...`)
   - Is the file called `mod.ini` and not `mod.ini.txt`? (In Explorer, turn on "File name extensions".)
   - Does `main` point to a file that exists?
   - Is the mod in `[mods] enabled`?
2. **You see `disabled: mod.ini ...`.** Go to the line indicated and read the message (see [section 3](#modini-errors-what-you-see)).
3. **You see `syntax error: init.luau:N`.** Open the file at line N. The most common errors: `=` where `==` belongs,
   a missing `end`, a forgotten `then`, unbalanced quotes.
4. **You see `permission '...' was not granted`.** Add the permission to `mod.ini` and enable the mod again.
5. **You see `unknown event`.** Check the name in [section 4.3](#43-events-and-fields): names are lowercase with `_`
   (`tab_opened`, not `TabOpened`).
6. **You see `attempt to index nil` or `attempt to call a nil value`.** The function does not exist in this version. See
   [section 5](#5-api-cheat-sheet) and check that the row says `works today`.
7. **You see `ran past its time budget`.** A loop does not finish, or the work per event is too large. Split the work,
   or use the right event (`command_finished` rather than a loop over `pane_text`). Raise `time_ms` only when it is really
   needed: the maximum is 200 ms.
8. **You see `rusty-luau.dll not found`.** The engine must sit next to `rterm.exe` or in `%LOCALAPPDATA%\Rusty`. In a
   local build, run `scripts/build-luau.sh` (or `.\build-luau.ps1` on Windows) and copy `target\mods\rusty-luau.dll`
   next to `rterm.exe`.
9. **Nothing appears in the log.** Check that `%LOCALAPPDATA%\Rusty\` exists and that the mod was enabled. A mod that
   fails to load only writes `[host]` lines.
10. **The mod works, but the change does not show.** Save `init.luau` again. A module in a subfolder (`lib\`) does not
    trigger a reload by itself, so save `init.luau` too.

---

## 9. Recipes and examples

Each recipe below uses only what is `works today`. The expected result of each one is what this version's host writes.

### Recipe 1. Log every tab opened and closed

Keeps a count of open tabs and writes a line for each opening and closing. It needs no permission.

**`mod.ini`**

```ini recipe=tab-log
name = tab-log
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=tab-log
-- Logs every tab that opens or closes, with how many are open now.
local open = 0

rusty.on("tab_opened", function(ev)
    open = open + 1
    rusty.log("tab " .. ev.tab .. " opened, " .. open .. " open")
end)

rusty.on("tab_closed", function(ev)
    open = open - 1
    rusty.log("tab " .. ev.tab .. " closed, " .. open .. " open")
end)
```

**Expected result** (two opening events and one closing event):

```text
tab-log [info] tab 1 opened, 1 open
tab-log [info] tab 2 opened, 2 open
tab-log [info] tab 1 closed, 1 open
```

### Recipe 2. Count commands and failures in the store

Counts the commands that finished and how many failed. The numbers survive a restart, because they are kept in the store.

**`mod.ini`**

```ini recipe=command-count
name = command-count
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=command-count
-- Counts finished commands and failures in the mod's store, so the numbers survive a restart.
rusty.on("command_finished", function(ev)
    local total = (rusty.store.get("commands") or 0) + 1
    rusty.store.set("commands", total)

    if ev.exit_code ~= nil and ev.exit_code ~= 0 then
        rusty.store.set("failed", (rusty.store.get("failed") or 0) + 1)
    end
    rusty.log("command " .. total .. " finished, exit " .. tostring(ev.exit_code))
end)
```

**Expected result** (three commands: exit code 0, exit code 1 and an unknown exit code):

```text
command-count [info] command 1 finished, exit 0
command-count [info] command 2 finished, exit 1
command-count [info] command 3 finished, exit nil
```

The store ends with `commands = 3` and `failed = 1`. To see the numbers, open
`%LOCALAPPDATA%\Rusty\mod-data\command-count\store.txt`.

### Recipe 3. Warn when a long command finishes

Shows a notification when a command takes ten seconds or more. Quick commands make no noise.

**`mod.ini`**

```ini recipe=long-command-notify
name = long-command-notify
version = 1.0.0
main = init.luau
api = 1
```

**`init.luau`**

```lua recipe=long-command-notify
-- Shows a notice when a command runs for at least ten seconds.
local LONG_MS = 10000

rusty.on("command_finished", function(ev)
    if ev.duration_ms ~= nil and ev.duration_ms >= LONG_MS then
        rusty.notify("command took " .. math.floor(ev.duration_ms / 1000) .. " s")
    end
end)
```

**Expected result**: a 500 ms command produces nothing; a 15 000 ms command produces
`long-command-notify: command took 15 s`. Notifications are limited to one per second.

### Recipe 4. Type a command with Ctrl+Alt+G

When you press Ctrl+Alt+G, Rusty types `git status` and Enter into the focused pane. The key is swallowed: the pane's
program does not receive it. **It needs `spawn`**, because typing into a shell runs commands.

**`mod.ini`**

```ini recipe=key-snippet
name = key-snippet
version = 1.0.0
main = init.luau
api = 1
permissions = spawn
```

**`init.luau`**

```lua recipe=key-snippet
-- Ctrl+Alt+G types "git status" and Enter into the focused pane.
-- Needs the spawn permission: typing into a shell runs commands.
rusty.on("key", function(ev)
    if ev.ctrl and ev.alt and ev.key == "g" then
        rusty.pane.send_text("git status\r", ev.pane)
        return "consume"
    end
end)
```

**Expected result**: Ctrl+Alt+G produces a request to type into the pane and swallows the key; other keys pass through.
Without `spawn` in `mod.ini`, the mod is disabled at load with `permission 'spawn' was not granted`.

### 9.1 The examples in `docs/mods-examples/`

The nine examples show the full API, including phase 2b functions. They **do not run in full today**, but their
`mod.ini` files (with `[setting.*]`) are already read. What each one still lacks:

| Example | Permissions | State today |
| --- | --- | --- |
| [`auto-tab-title`](mods-examples/auto-tab-title/) | none | `phase 2b`: lacks `pane.process_name` and `timer.after` |
| [`clock`](mods-examples/clock/) | none | `phase 2b`: lacks `timer.every` and `ui.status.segment` |
| [`command-duration`](mods-examples/command-duration/) | none | `phase 2b`: lacks `ui.tab.decorate`, `ui.tab.clear` and `notify` with options |
| [`copy-last-output`](mods-examples/copy-last-output/) | `clipboard` | `phase 2b`: lacks `ui.palette.add` and `notify` with options |
| [`git-branch`](mods-examples/git-branch/) | `fs_read` | `phase 2b`: lacks `fs.*` and `ui.status.*` |
| [`kitchen-sink`](mods-examples/kitchen-sink/) | `clipboard` | `phase 2b`: lacks `config.get`, `keys.bind`, `theme.*` and `ui.*` |
| [`quick-snippets`](mods-examples/quick-snippets/) | `spawn` | `phase 2b`: lacks `keys.bind` and `ui.*` |
| [`theme-by-time`](mods-examples/theme-by-time/) | none | `phase 2b`: lacks `theme.set` and `timer.every` |
| [`url-highlight`](mods-examples/url-highlight/) | none | `phase 2b`: lacks `regex.compile`, `ui.highlight.add` and `ui.palette.add` |

What each example uses is marked at the top of its `init.luau` with `Needs phase 2`. The intent is that, once the
missing functions arrive, the example runs without editing, and the note goes away with it.

---

## 10. Roadmap and how to request a function

### 10.1 What is coming

| Stage | Delivery | State |
| --- | --- | --- |
| Phase 1 | Luau engine, host, core API (`rusty.on`, `log`, `store`, `action`, `notify`, `pane.send_text`), tests | `works today` |
| Phase 2a | **window wiring**: `[mods] enabled`, event dispatch, running the requests, hot reload, taskbar alert | `works today` |
| Phase 2b, first part | settings (`[setting.*]`, `rusty.settings`), `rusty.time`, `rusty.os`, `rusty.env`, `rusty.path`, `rusty.str`, tab and pane API, pane text, clipboard, `rusty.open_url`, `rusty.search.open`, `rusty.api.has` | `works today` |
| Phase 2b, the rest | status bar, overlays (popups), command palette, context menus, highlights, opt-in timers, `rusty.fs`, `rusty.spawn`, `rusty.regex`, `rusty.config.get`, `notify` with options, the `output_line` event, `rusty.pane.process_name`, `rusty.search.close`, a **Mods** section in `rusty-config`, mod themes and keys | `phase 2b` |
| Later | `rusty mod check` (validate without opening the terminal), `rusty mod run` (run with recorded events) | `phase 2b` |

### 10.2 How to request a function

A new function enters the API when someone shows a real problem. To propose one:

1. **Describe the problem**, not the function. "I want to read the last command's output without copying it" is better
   than "I want `rusty.pane.last_output`".
2. **Show the code you would like to write.** A 10-line snippet is enough.
3. **Say which permission it would need.** If it reads what is on screen, it is `pane_text`; if it runs something, it is `spawn`.
4. **Say why `rusty.action` or an event does not solve it.** Often one of them does, and that saves a function.

The open points (what to do about the store limit, the check of action names, the ABI version) are in
[section 16 of the technical reference](MODS.md#16-pendências-e-perguntas-em-aberto). Your opinion on them is welcome.

### 10.3 Compatibility

- Within the **same API version**, Rusty only adds: new functions, new event fields, new options. A mod written for
  `api = 1` keeps working.
- A breaking change (renaming, removing a function) only comes with a new `api` number, and the previous version keeps
  loading for at least one product version, with a warning in the log.
- Event fields: ignore the ones you do not know.

---

## 11. Sharing a mod

### 11.1 Package format

A mod is distributed as a **zip** with one folder at its root, named like the mod:

```text
hello-1.0.0.zip
  hello/
    mod.ini
    init.luau
    README.md        optional, but recommended: what it does, its permissions and how to configure it
    helpers.luau     optional
```

To install: extract the `hello` folder into `%APPDATA%\Rusty\mods\`.

### 11.2 Name and version rules

- **Name**: lowercase letters, digits and hyphens (`git-branch`, `clock2`). Up to 48 bytes. Equal to the folder name.
- **Version**: `major.minor.patch`, such as `1.2.0`. Raise `minor` for new features and `patch` for fixes.
- **`api = 1`** is the API version the mod was written for. A mod with `api = 2` does not run on a Rusty that only knows
  version 1, and it gets the message `unsupported api 2, this build provides api 1`.

### 11.3 Checklist before publishing

- [ ] `mod.ini` passes without errors (the format is in [section 3](#3-modini-reference)).
- [ ] Only the permissions the code needs are listed, and the README explains why.
- [ ] No secrets in the code or the package (tokens, passwords, personal paths).
- [ ] The mod runs with the default `time_ms` and `memory_mb`, or the README says why not.
- [ ] Text shown on screen is in English, like the rest of Rusty.
- [ ] You tested by saving the file (reload) and checked `mods.log`.

### 11.4 An idea for later (it does not exist)

A public registry of mods, with search and updates, is an **idea**. There is no registry and no package signing:
installing a mod means copying a folder, and trust is trust in the source. If that ever exists, it needs signing and a
review of permissions before publishing. Until then, share the zip through whatever channel you already use.
