<#
.SYNOPSIS
  Installs Rusty (rterm.exe) for the current user. No admin rights, no COM.

.DESCRIPTION
  Creates, all under the current user:
    - %LOCALAPPDATA%\Programs\Rusty\rterm.exe, rusty-config.exe, rusty-luau.dll (the mods engine,
      next to rterm.exe; when it is missing the install says so and mods stay disabled) and a copy
      of uninstall.ps1
    - Explorer context menu "Open in Rusty" on folders, folder background and drives
      (HKCU\Software\Classes\{Directory,Directory\Background,Drive}\shell\Rusty)
    - HKCU\Software\Rusty\InstallDir: the install folder with a trailing backslash, the form the MSI
      writes (installer\rusty.wxs). uninstall.ps1 removes it.
    - Start Menu shortcut "Rusty.lnk" (and Desktop with -Desktop)
    - the Unix commands: bin\rusty-utils.exe plus a hard link (copy as fallback) per command
      (ls.exe, grep.exe, ...) and rusty-unix.ps1, the PowerShell alias override script
    - the prompt: bin\rusty-prompt.exe and shell\rusty-init.ps1
    - optionally a marker block in the PowerShell profiles that loads the prompt (-PromptProfile)
    - optionally the install and bin folders in the user PATH (-AddToPath)
    - optionally %APPDATA%\Rusty\mods\ for mods (-Mods), with the hello example disabled
  Running it again is safe: every step overwrites what a previous run created.
  scripts\uninstall.ps1 removes everything this script creates.

  The .lnk files are written byte by byte (MS-SHLLINK), so WScript.Shell / IShellLink are
  never used. Their layout is checked on Linux by scripts\install-check.py.

.PARAMETER Source
  Path of rterm.exe to install. Default: rterm.exe next to this script, then the usual
  cargo output folders of this repository (release builds).

.PARAMETER InstallDir
  Destination folder. Default: %LOCALAPPDATA%\Programs\Rusty.

.PARAMETER Shell
  Shell opened by the context menu: auto (pwsh, then powershell, then cmd), pwsh, powershell or cmd.

.PARAMETER Desktop
  Also creates a Desktop shortcut.

.PARAMETER AddToPath
  Appends the install folder to the user PATH.

.PARAMETER NoContextMenu
  Skips the Explorer context menu.

.PARAMETER NoStartMenu
  Skips the Start Menu shortcut.

.PARAMETER UtilsSource
  Path of rusty-utils.exe. Default: next to this script, then the usual cargo output folders.

.PARAMETER NoUtils
  Skips the Unix commands.

.PARAMETER Icon
  Icon of the Start Menu shortcut and of the context menu: rusted (rterm.exe,0, default) or
  forged (rterm.exe,1).

.PARAMETER ConfigSource
  Path of rusty-config.exe. Default: next to this script, then the usual cargo output folders.

.PARAMETER PromptSource
  Path of rusty-prompt.exe. Default: next to this script, then the usual cargo output folders.

.PARAMETER NoPrompt
  Skips rusty-prompt.exe and shell\rusty-init.ps1.

.PARAMETER PromptProfile
  Adds (or updates) a marker block in the CurrentUserCurrentHost profile of pwsh and
  powershell that loads shell\rusty-init.ps1. Running it again never duplicates the block;
  uninstall.ps1 removes it.

.PARAMETER Mods
  Creates %APPDATA%\Rusty\mods\ (one folder per mod). When the package or the tree has
  docs\mods-template\hello, copies it there as a disabled example: a mod runs only after its name
  is in [mods] enabled of rusty.conf. An existing hello folder is never overwritten.
#>
[CmdletBinding()]
param(
    [string]$Source,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Rusty'),
    [ValidateSet('auto', 'pwsh', 'powershell', 'cmd')]
    [string]$Shell = 'auto',
    [switch]$Desktop,
    [switch]$AddToPath,
    [switch]$NoContextMenu,
    [switch]$NoStartMenu,
    [string]$UtilsSource,
    [switch]$NoUtils,
    [ValidateSet('rusted', 'forged')]
    [string]$Icon = 'rusted',
    [string]$ConfigSource,
    [string]$PromptSource,
    [switch]$NoPrompt,
    [switch]$PromptProfile,
    [switch]$Mods
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# ----------------------------------------------------------------------------------------------
# Constants. The values below are also read by scripts/install-check.py (keep the format).

$MenuText = 'Open in Rusty'
$MenuKeyName = 'Rusty'
$MenuSubKeys = @(
    'Software\Classes\Directory\shell',
    'Software\Classes\Directory\Background\shell',
    'Software\Classes\Drive\shell'
)
# rterm has no --cwd yet, so the directory travels inside --cmd. %V is the folder, expanded by
# Explorer. PowerShell reads it from a single-quoted string (no backslash-before-quote problem
# for drive roots such as C:\). cmd gets "%V." for the same reason ("C:\." is the same folder).
$PsArguments = "-NoLogo -NoExit -Command Set-Location -LiteralPath '%V'"
$CmdArguments = 'cmd.exe /k cd /d \"%V.\"'

# .lnk (MS-SHLLINK) fields. LinkFlags: HasLinkInfo | HasName | HasWorkingDir | HasIconLocation | IsUnicode
$LnkFlags = 0x000000D6
$LnkShowNormal = 1
$LnkDescription = 'Rusty terminal'

# Icon groups embedded in rterm.exe (resource order): 0 = rusted, 1 = forged.
$IconIndexRusted = 0
$IconIndexForged = 1

# The MSI's key (installer\rusty.wxs). Same values in uninstall.ps1.
$RustyRegKey = 'Software\Rusty'
$InstallDirValueName = 'InstallDir'

# ----------------------------------------------------------------------------------------------
# Helpers

function Write-Step([string]$Text) {
    Write-Host "  $Text"
}

# Looks for a built program: the explicit path, else next to this script, else the package root,
# else the build outputs (cargo, and target\mods for rusty-luau.dll). Returns $null when it is not
# found (an explicit path that does not exist is an error).
function Find-Binary([string]$Name, [string]$Override) {
    if ($Override) {
        if (-not (Test-Path -LiteralPath $Override -PathType Leaf)) {
            throw "Not found: $Override"
        }
        return (Resolve-Path -LiteralPath $Override).ProviderPath
    }
    $root = Split-Path -Parent $PSScriptRoot
    $candidates = @(
        (Join-Path $PSScriptRoot $Name),
        (Join-Path $root $Name),
        (Join-Path $root "target\release\$Name"),
        (Join-Path $root "target\x86_64-pc-windows-msvc\release\$Name"),
        (Join-Path $root "target\x86_64-pc-windows-gnu\release\$Name"),
        (Join-Path $root "target\mods\$Name")
    )
    foreach ($c in $candidates) {
        if (Test-Path -LiteralPath $c -PathType Leaf) { return $c }
    }
    return $null
}

function Find-Source {
    $found = Find-Binary 'rterm.exe' $Source
    if (-not $found) {
        throw 'rterm.exe not found. Run "cargo build --release" or pass -Source <path>.'
    }
    return $found
}

# Copies a program unless it already is the destination. A running program cannot be replaced.
function Copy-Exe([string]$From, [string]$To) {
    $same = (Test-Path -LiteralPath $To) -and ((Resolve-Path -LiteralPath $To).ProviderPath -ieq $From)
    if ($same) { return }
    try {
        Copy-Item -LiteralPath $From -Destination $To -Force
    } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
        throw "Cannot overwrite $To (in use?): $($_.Exception.Message)"
    }
}

function Get-IconIndex {
    if ($Icon -eq 'forged') { return $IconIndexForged }
    return $IconIndexRusted
}

# Name of the shell program the context menu starts.
function Resolve-ShellName {
    if ($Shell -ne 'auto') { return "$Shell.exe" }
    foreach ($name in @('pwsh', 'powershell')) {
        if (Get-Command -Name "$name.exe" -CommandType Application -ErrorAction SilentlyContinue) {
            return "$name.exe"
        }
    }
    return 'cmd.exe'
}

# Full command line of the context-menu verb.
function New-VerbCommand([string]$Exe, [string]$ShellName) {
    if ($ShellName -eq 'cmd.exe') {
        $inner = $CmdArguments
    } else {
        $inner = "$ShellName $PsArguments"
    }
    return ('"{0}" --cmd "{1}"' -f $Exe, $inner)
}

function Install-ContextMenu([string]$Exe, [string]$ShellName, [int]$IconIndex) {
    $command = New-VerbCommand $Exe $ShellName
    foreach ($parent in $MenuSubKeys) {
        $path = "$parent\$MenuKeyName"
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($path)
        try {
            $key.SetValue('', $MenuText)
            $key.SetValue('Icon', ('"{0}",{1}' -f $Exe, $IconIndex))
        } finally {
            $key.Close()
        }
        $cmdKey = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey("$path\command")
        try {
            $cmdKey.SetValue('', $command)
        } finally {
            $cmdKey.Close()
        }
    }
    Write-Step "Context menu: '$MenuText' ($ShellName)"
}

# ---- .lnk writer (MS-SHLLINK, no COM) --------------------------------------------------------
#
# Layout, in file order:
#   ShellLinkHeader     76 bytes: size 0x4C, LinkCLSID, LinkFlags, attributes, 3 FILETIMEs,
#                       file size, icon index, show command, hot key, 10 reserved bytes
#   (LinkTargetIDList   omitted: it is optional; the shell rebuilds it from LinkInfo)
#   LinkInfo            VolumeID (fixed drive, no label) + LocalBasePath (ANSI and Unicode)
#   StringData          NAME, WORKING_DIR, ICON_LOCATION as UTF-16 with a 16-bit length
#   ExtraData           a 4-byte TerminalBlock (zero)
function New-LnkBytes([string]$Target, [string]$WorkDir, [string]$IconPath, [int]$IconIndex) {
    $ms = New-Object System.IO.MemoryStream
    $w = New-Object System.IO.BinaryWriter($ms)
    $ansi = [System.Text.Encoding]::ASCII      # non-ASCII becomes '?'; the Unicode copy is exact
    $uni = [System.Text.Encoding]::Unicode     # UTF-16LE

    # ShellLinkHeader
    $w.Write([uint32]0x4C)
    $w.Write([byte[]](0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00,
                      0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46))   # 00021401-0000-0000-C000-000000000046
    $w.Write([uint32]$LnkFlags)
    $w.Write([uint32]0x20)                    # FILE_ATTRIBUTE_ARCHIVE
    $w.Write([uint64]0)                       # CreationTime
    $w.Write([uint64]0)                       # AccessTime
    $w.Write([uint64]0)                       # WriteTime
    $w.Write([uint32]0)                       # FileSize
    $w.Write([int32]$IconIndex)
    $w.Write([uint32]$LnkShowNormal)
    $w.Write([uint16]0)                       # HotKey
    $w.Write([uint16]0)                       # Reserved1
    $w.Write([uint32]0)                       # Reserved2
    $w.Write([uint32]0)                       # Reserved3

    # LinkInfo, header size 0x24 (with the optional Unicode offsets)
    $baseAnsi = $ansi.GetBytes($Target)
    $baseUni = $uni.GetBytes($Target)
    $headerSize = 0x24
    $volumeSize = 0x11                        # 16 fixed bytes + empty NUL-terminated label
    $volumeOffset = $headerSize
    $baseOffset = $volumeOffset + $volumeSize
    $suffixOffset = $baseOffset + $baseAnsi.Length + 1
    $baseUniOffset = $suffixOffset + 1
    $suffixUniOffset = $baseUniOffset + $baseUni.Length + 2
    $linkInfoSize = $suffixUniOffset + 2
    $w.Write([uint32]$linkInfoSize)
    $w.Write([uint32]$headerSize)
    $w.Write([uint32]1)                       # VolumeIDAndLocalBasePath
    $w.Write([uint32]$volumeOffset)
    $w.Write([uint32]$baseOffset)
    $w.Write([uint32]0)                       # CommonNetworkRelativeLinkOffset
    $w.Write([uint32]$suffixOffset)
    $w.Write([uint32]$baseUniOffset)
    $w.Write([uint32]$suffixUniOffset)
    $w.Write([uint32]$volumeSize)             # VolumeID
    $w.Write([uint32]3)                       # DRIVE_FIXED
    $w.Write([uint32]0)                       # DriveSerialNumber
    $w.Write([uint32]0x10)                    # VolumeLabelOffset
    $w.Write([byte]0)                         # empty label
    $w.Write([byte[]]$baseAnsi)
    $w.Write([byte]0)
    $w.Write([byte]0)                         # CommonPathSuffix (empty)
    $w.Write([byte[]]$baseUni)
    $w.Write([uint16]0)
    $w.Write([uint16]0)                       # CommonPathSuffixUnicode (empty)

    # StringData (IsUnicode): NAME, WORKING_DIR, ICON_LOCATION
    foreach ($s in @($LnkDescription, $WorkDir, $IconPath)) {
        $w.Write([uint16]$s.Length)
        $w.Write([byte[]]$uni.GetBytes($s))
    }

    # ExtraData: TerminalBlock
    $w.Write([uint32]0)

    $w.Flush()
    $bytes = $ms.ToArray()
    $w.Close()
    return , $bytes
}

function Install-Shortcut([string]$Path, [string]$Exe, [int]$IconIndex) {
    $bytes = New-LnkBytes $Exe (Split-Path -Parent $Exe) $Exe $IconIndex
    [System.IO.File]::WriteAllBytes($Path, $bytes)
    Write-Step "Shortcut: $Path"
}

# ---- Mods: rusty-luau.dll (the engine) and -Mods ---------------------------------------------

# rterm.exe loads the engine from its own folder first, then from %LOCALAPPDATA%\Rusty, and opens it
# only when a mod is enabled. So a missing DLL is not an error: the mods just stay disabled.
$LuauExeName = 'rusty-luau.dll'
$ModsDllName = 'rusty_mods.dll'
$UiDllName = 'rusty_ui.dll'
$ModsTemplateRel = 'docs\mods-template\hello'

# Copies rusty-luau.dll next to rterm.exe (the same folder, so rterm.exe finds it first).
function Install-Engine([string]$Dir) {
    $engine = Find-Binary $LuauExeName $null
    if (-not $engine) {
        Write-Step "$LuauExeName not found: mods stay disabled (dev trees: scripts\build-luau.ps1 builds it)"
        return
    }
    $dest = Join-Path $Dir $LuauExeName
    Copy-Exe $engine $dest
    Write-Step "Copied: $dest"
}

# Copies rusty_mods.dll, the mods host (mods-dll\, built with the workspace), next to rterm.exe.
# rterm.exe loads it only when a mod is enabled, from the same places as the engine.
function Install-ModHost([string]$Dir) {
    $host_dll = Find-Binary $ModsDllName $null
    if (-not $host_dll) {
        Write-Step "$ModsDllName not found: mods stay disabled (dev trees: cargo build -p rusty-mods builds it)"
        return
    }
    $dest = Join-Path $Dir $ModsDllName
    Copy-Exe $host_dll $dest
    Write-Step "Copied: $dest"
}

# Copies rusty_ui.dll, the settings modal (ui-dll\, built with the workspace), next to rterm.exe.
# rterm.exe loads it when Ctrl+, opens the settings; without it the settings open in their own window.
function Install-UiHost([string]$Dir) {
    $ui_dll = Find-Binary $UiDllName $null
    if (-not $ui_dll) {
        Write-Step "$UiDllName not found: Ctrl+, opens the settings in their own window (dev trees: cargo build -p rusty-ui builds it)"
        return
    }
    $dest = Join-Path $Dir $UiDllName
    Copy-Exe $ui_dll $dest
    Write-Step "Copied: $dest"
}

# -Mods: %APPDATA%\Rusty\mods, and the hello example when the package or tree has it. The example
# is copied disabled (mods run only after their name is in [mods] enabled of rusty.conf), and an
# existing hello folder is kept as it is.
function Install-Mods {
    if (-not $env:APPDATA) { throw 'APPDATA is not set; cannot create the mods folder.' }
    $modsDir = Join-Path $env:APPDATA 'Rusty\mods'
    New-Item -ItemType Directory -Path $modsDir -Force | Out-Null
    Write-Step "Mods folder: $modsDir"
    $template = Join-Path (Split-Path -Parent $PSScriptRoot) $ModsTemplateRel
    if (-not (Test-Path -LiteralPath $template -PathType Container)) {
        Write-Step "No $ModsTemplateRel in this package; the folder is empty (examples: docs\mods-examples)"
        return
    }
    $target = Join-Path $modsDir 'hello'
    if (Test-Path -LiteralPath $target) {
        Write-Step "Kept (already there): $target"
        return
    }
    Copy-Item -LiteralPath $template -Destination $target -Recurse
    Write-Step "Mod example, disabled (add 'hello' to [mods] enabled in rusty.conf): $target"
}

# ---- registry: HKCU\Software\Rusty\InstallDir ------------------------------------------------

# Writes the install folder the way the MSI does: with a trailing backslash (Windows Installer
# stores [INSTALLDIR] that way), so scripts\msi-smoke.ps1 and scripts\install-check.py read both alike.
function Set-InstallDirValue([string]$Dir) {
    $full = [System.IO.Path]::GetFullPath($Dir)
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($RustyRegKey)
    try {
        $key.SetValue($InstallDirValueName, $full.TrimEnd('\') + '\')
    } finally {
        $key.Close()
    }
    Write-Step "Registry: HKCU\$RustyRegKey\$InstallDirValueName"
}

# ---- user PATH -------------------------------------------------------------------------------

function Get-UserPathRaw {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        # Keep %VARS% unexpanded so rewriting the value does not flatten other entries.
        return [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    } finally {
        $key.Close()
    }
}

function Set-UserPathRaw([string]$Value) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $key.SetValue('Path', $Value, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
        $key.Close()
    }
}

# Tells running programs (Explorer) that the environment changed. Failure is not fatal.
function Send-EnvironmentChange {
    try {
        if (-not ('RustyInstall.Native' -as [type])) {
            Add-Type -Namespace RustyInstall -Name Native -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true, CharSet = System.Runtime.InteropServices.CharSet.Auto)]
public static extern System.IntPtr SendMessageTimeout(System.IntPtr hWnd, uint Msg, System.UIntPtr wParam, string lParam, uint flags, uint timeout, out System.UIntPtr result);
'@
        }
        $result = [UIntPtr]::Zero
        # HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG
        [void][RustyInstall.Native]::SendMessageTimeout([IntPtr]0xFFFF, 0x1A, [UIntPtr]::Zero, 'Environment', 2, 5000, [ref]$result)
    } catch {
        Write-Warning 'Could not notify Explorer of the PATH change.'
    }
}

function Add-ToUserPath([string]$Dir) {
    $entries = @((Get-UserPathRaw) -split ';' | Where-Object { $_ -ne '' })
    $wanted = $Dir.TrimEnd('\')
    foreach ($e in $entries) {
        if ($e.TrimEnd('\') -ieq $wanted) {
            Write-Step "PATH: already has $Dir"
            return
        }
    }
    Set-UserPathRaw ((@($entries) + $Dir) -join ';')
    Send-EnvironmentChange
    Write-Step "PATH: added $Dir"
}

# ---- Unix commands (rusty-utils) -------------------------------------------------------------

$UtilsExeName = 'rusty-utils.exe'
$BinDirName = 'bin'
$AliasScriptName = 'rusty-unix.ps1'

# Copies rusty-utils.exe to bin\ and creates one hard link (or copy) per command next to it.
function Install-Utils([string]$Source, [string]$Dir) {
    $bin = Join-Path $Dir $BinDirName
    New-Item -ItemType Directory -Path $bin -Force | Out-Null
    $exe = Join-Path $bin $UtilsExeName
    Copy-Exe $Source $exe
    $names = @(& $exe --list)
    foreach ($n in $names) {
        $link = Join-Path $bin "$n.exe"
        try {
            if (Test-Path -LiteralPath $link) { Remove-Item -LiteralPath $link -Force }
            New-Item -ItemType HardLink -Path $link -Target $exe | Out-Null
        } catch {
            Copy-Item -LiteralPath $exe -Destination $link -Force
        }
    }
    foreach ($candidate in @((Join-Path (Split-Path -Parent $PSScriptRoot) "utils\shell\$AliasScriptName"), (Join-Path $PSScriptRoot $AliasScriptName))) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
            Copy-Item -LiteralPath $candidate -Destination (Join-Path $Dir $AliasScriptName) -Force
            break
        }
    }
    Write-Step "Unix commands: $($names.Count) in $bin"
}

# ---- Prompt (rusty-prompt + rusty-init.ps1) --------------------------------------------------

$PromptExeName = 'rusty-prompt.exe'
$InitScriptName = 'rusty-init.ps1'
$ShellDirName = 'shell'
# The profile block. <DIR> is the install folder; the default one is written as
# $env:LOCALAPPDATA\Programs\Rusty so the profile does not depend on the user name.
$PromptBlockBegin = '# >>> rusty-prompt >>>'
$PromptBlockEnd = '# <<< rusty-prompt <<<'
$PromptBlockBody = @(
    'if (Test-Path "<DIR>\bin\rusty-prompt.exe") {',
    '    $global:RustyPromptExe = "<DIR>\bin\rusty-prompt.exe"',
    '    . "<DIR>\shell\rusty-init.ps1"',
    '}'
)
# Matches a whole block (inner form: no surrounding line breaks).
$PromptBlockPattern = '(?s)# >>> rusty-prompt >>>.*?# <<< rusty-prompt <<<'
$DefaultInstallText = '$env:LOCALAPPDATA\Programs\Rusty'

function Find-InitScript {
    foreach ($c in @((Join-Path (Split-Path -Parent $PSScriptRoot) "shell\$InitScriptName"), (Join-Path $PSScriptRoot $InitScriptName))) {
        if (Test-Path -LiteralPath $c -PathType Leaf) { return $c }
    }
    return $null
}

# Copies rusty-prompt.exe to bin\ and rusty-init.ps1 to shell\. Returns $true if both are in place.
function Install-Prompt([string]$PromptExe, [string]$Dir) {
    $bin = Join-Path $Dir $BinDirName
    New-Item -ItemType Directory -Path $bin -Force | Out-Null
    Copy-Exe $PromptExe (Join-Path $bin $PromptExeName)
    $init = Find-InitScript
    if (-not $init) {
        Write-Warning "$InitScriptName not found; the prompt script was skipped."
        return $false
    }
    $shellDir = Join-Path $Dir $ShellDirName
    New-Item -ItemType Directory -Path $shellDir -Force | Out-Null
    Copy-Item -LiteralPath $init -Destination (Join-Path $shellDir $InitScriptName) -Force
    Write-Step "Prompt: $bin\$PromptExeName, $shellDir\$InitScriptName"
    return $true
}

function New-PromptBlock([string]$Dir) {
    if ($Dir.TrimEnd('\') -ieq (Join-Path $env:LOCALAPPDATA 'Programs\Rusty')) {
        $text = $DefaultInstallText
    } else {
        $text = $Dir.TrimEnd('\') -replace '([`$"])', '`$1'    # keep it literal inside double quotes
    }
    $lines = @($PromptBlockBegin) + @($PromptBlockBody | ForEach-Object { $_.Replace('<DIR>', $text) }) + @($PromptBlockEnd)
    return ($lines -join "`r`n")
}

# CurrentUserCurrentHost profile of each installed PowerShell (asked to the shell itself, so
# redirected Documents folders are honoured).
function Get-ProfilePaths {
    $paths = @()
    foreach ($name in @('pwsh', 'powershell')) {
        if (-not (Get-Command -Name "$name.exe" -CommandType Application -ErrorAction SilentlyContinue)) { continue }
        try {
            $out = & "$name.exe" -NoLogo -NoProfile -NonInteractive -Command '$PROFILE.CurrentUserCurrentHost'
            $path = ([string]($out | Select-Object -First 1)).Trim()
            if ($path -and ($paths -inotcontains $path)) { $paths += $path }
        } catch {
            Write-Warning "Could not read the $name profile path."
        }
    }
    return $paths
}

# Adds the block to one profile, or replaces the one already there. Bytes outside the block are
# kept as they are (Latin-1 round trip); the block itself is ASCII.
function Set-PromptBlock([string]$ProfilePath, [string]$Block) {
    $latin1 = [System.Text.Encoding]::GetEncoding(28591)
    $dir = Split-Path -Parent $ProfilePath
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    $text = ''
    if (Test-Path -LiteralPath $ProfilePath -PathType Leaf) {
        $bytes = [System.IO.File]::ReadAllBytes($ProfilePath)
        if ($bytes -contains 0) {
            Write-Warning "Skipped $ProfilePath (not an 8-bit text file)."
            return
        }
        $text = $latin1.GetString($bytes)
    }
    $m = [regex]::Match($text, $PromptBlockPattern)
    if ($m.Success) {
        $new = $text.Substring(0, $m.Index) + $Block + $text.Substring($m.Index + $m.Length)
        Write-Step "Profile: block updated in $ProfilePath"
    } elseif ($text.Length -eq 0) {
        $new = $Block + "`r`n"
        Write-Step "Profile: created $ProfilePath"
    } else {
        $new = $text + "`r`n" + $Block + "`r`n"
        Write-Step "Profile: block added to $ProfilePath"
    }
    if ($new -ne $text) {
        [System.IO.File]::WriteAllBytes($ProfilePath, $latin1.GetBytes($new))
    }
}

# ----------------------------------------------------------------------------------------------
# Main

$src = Find-Source
$dest = Join-Path $InstallDir 'rterm.exe'
$iconIndex = Get-IconIndex
Write-Host "Installing Rusty to $InstallDir"

New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
Copy-Exe $src $dest
Write-Step "Copied: $dest"
Set-InstallDirValue $InstallDir

$configSrc = Find-Binary 'rusty-config.exe' $ConfigSource
if ($configSrc) {
    Copy-Exe $configSrc (Join-Path $InstallDir 'rusty-config.exe')
    Write-Step "Copied: $(Join-Path $InstallDir 'rusty-config.exe')"
} else {
    Write-Warning 'rusty-config.exe not found; skipped.'
}

Install-Engine $InstallDir
Install-ModHost $InstallDir
Install-UiHost $InstallDir

$uninstallSrc = Join-Path $PSScriptRoot 'uninstall.ps1'
if (Test-Path -LiteralPath $uninstallSrc -PathType Leaf) {
    Copy-Item -LiteralPath $uninstallSrc -Destination (Join-Path $InstallDir 'uninstall.ps1') -Force
}

if (-not $NoContextMenu) {
    Install-ContextMenu $dest (Resolve-ShellName) $iconIndex
}
if (-not $NoStartMenu) {
    Install-Shortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Rusty.lnk') $dest $iconIndex
}
if ($Desktop) {
    Install-Shortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rusty.lnk') $dest $iconIndex
}
$utilsSrc = $null
if (-not $NoUtils) {
    $utilsSrc = Find-Binary $UtilsExeName $UtilsSource
    if ($utilsSrc) {
        Install-Utils $utilsSrc $InstallDir
    } else {
        Write-Warning 'rusty-utils.exe not found; Unix commands skipped.'
    }
}
$promptReady = $false
if (-not $NoPrompt) {
    $promptSrc = Find-Binary $PromptExeName $PromptSource
    if ($promptSrc) {
        $promptReady = Install-Prompt $promptSrc $InstallDir
    } else {
        Write-Warning 'rusty-prompt.exe not found; prompt skipped.'
    }
}
if ($PromptProfile) {
    if ($promptReady) {
        $block = New-PromptBlock $InstallDir
        foreach ($profilePath in (Get-ProfilePaths)) { Set-PromptBlock $profilePath $block }
    } else {
        Write-Warning 'Prompt not installed; profiles left unchanged.'
    }
}
if ($Mods) {
    Install-Mods
}
if ($AddToPath) {
    Add-ToUserPath $InstallDir
    if ($utilsSrc -or $promptReady) { Add-ToUserPath (Join-Path $InstallDir $BinDirName) }
}

Write-Host 'Done.'
