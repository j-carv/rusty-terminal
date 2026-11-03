<#
.SYNOPSIS
  Removes everything scripts\install.ps1 created for the current user. No admin rights, no COM.

.DESCRIPTION
  Removes the Explorer context menu keys, the HKCU\Software\Rusty\InstallDir value (and the key, if
  nothing is left in it), the Start Menu and Desktop shortcuts, the install
  folder's PATH entries, the rusty-prompt block from the PowerShell profiles, and the files
  copied to the install folder (bin\, shell\, rterm.exe, rusty-config.exe, rusty-luau.dll; the
  folder itself only if it ends up empty). Safe to run when nothing is installed or when run twice.
  The user's data in %LOCALAPPDATA%\Rusty (z.txt, prompt.ini, themes, config, mod data) and the
  mods in %APPDATA%\Rusty\mods are never touched.

.PARAMETER InstallDir
  Folder given to install.ps1. Default: %LOCALAPPDATA%\Programs\Rusty.
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\Rusty')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Run from the installed copy (rterm.exe next to this script) without -InstallDir: clean that folder.
if (-not $PSBoundParameters.ContainsKey('InstallDir') -and (Test-Path -LiteralPath (Join-Path $PSScriptRoot 'rterm.exe') -PathType Leaf)) {
    $InstallDir = $PSScriptRoot
}

# Same values as install.ps1.
$MenuKeyName = 'Rusty'
$MenuSubKeys = @(
    'Software\Classes\Directory\shell',
    'Software\Classes\Directory\Background\shell',
    'Software\Classes\Drive\shell'
)

# Same values as install.ps1.
$RustyRegKey = 'Software\Rusty'
$InstallDirValueName = 'InstallDir'

# Same values as install.ps1.
$LuauExeName = 'rusty-luau.dll'
$ModsDllName = 'rusty_mods.dll'
$UiDllName = 'rusty_ui.dll'

# Same values as install.ps1.
$PromptExeName = 'rusty-prompt.exe'
$InitScriptName = 'rusty-init.ps1'
$ShellDirName = 'shell'
# A whole block with the line break before and after it (the install adds one of each).
$PromptBlockPattern = '(?s)\r?\n?# >>> rusty-prompt >>>.*?# <<< rusty-prompt <<<\r?\n?'

function Write-Step([string]$Text) {
    Write-Host "  $Text"
}

function Remove-ContextMenu {
    foreach ($parent in $MenuSubKeys) {
        $path = "$parent\$MenuKeyName"
        # throwOnMissingSubKey = $false: nothing to do when it is already gone.
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKeyTree($path, $false)
    }
    Write-Step 'Context menu removed'
}

# Removes InstallDir when it names the folder being removed (install.ps1 writes it, with a trailing
# backslash), then HKCU\Software\Rusty when nothing is left in it. Another folder's value is kept.
function Remove-InstallDirValue([string]$Dir) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($RustyRegKey, $true)
    if (-not $key) { return }
    try {
        $value = [string]$key.GetValue($InstallDirValueName, '')
        if ($value -ne '' -and $value.TrimEnd('\') -ieq [System.IO.Path]::GetFullPath($Dir).TrimEnd('\')) {
            $key.DeleteValue($InstallDirValueName)
            Write-Step "Registry: HKCU\$RustyRegKey\$InstallDirValueName removed"
        }
        $empty = ($key.ValueCount -eq 0) -and ($key.SubKeyCount -eq 0)
    } finally {
        $key.Close()
    }
    if ($empty) {
        [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($RustyRegKey, $false)
    }
}

function Remove-Shortcut([string]$Path) {
    if (Test-Path -LiteralPath $Path -PathType Leaf) {
        Remove-Item -LiteralPath $Path -Force
        Write-Step "Removed: $Path"
    }
}

function Remove-FromUserPath([string]$Dir) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
    try {
        $raw = [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        $entries = @($raw -split ';' | Where-Object { $_ -ne '' })
        $wanted = $Dir.TrimEnd('\')
        $kept = @($entries | Where-Object { $_.TrimEnd('\') -ine $wanted })
        if ($kept.Count -eq $entries.Count) { return }
        $key.SetValue('Path', ($kept -join ';'), [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally {
        $key.Close()
    }
    Write-Step "PATH: removed $Dir"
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

# CurrentUserCurrentHost profile of each installed PowerShell.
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

# Removes the rusty-prompt block from the profiles. Bytes outside the block stay as they are.
function Remove-PromptBlock {
    $latin1 = [System.Text.Encoding]::GetEncoding(28591)
    foreach ($profilePath in (Get-ProfilePaths)) {
        if (-not (Test-Path -LiteralPath $profilePath -PathType Leaf)) { continue }
        $bytes = [System.IO.File]::ReadAllBytes($profilePath)
        if ($bytes -contains 0) { continue }
        $text = $latin1.GetString($bytes)
        $new = [regex]::Replace($text, $PromptBlockPattern, '')
        if ($new -ne $text) {
            [System.IO.File]::WriteAllBytes($profilePath, $latin1.GetBytes($new))
            Write-Step "Profile: block removed from $profilePath"
        }
    }
}

# Removes rusty-prompt.exe and shell\rusty-init.ps1 (and shell\ if empty).
function Remove-Prompt([string]$Dir) {
    $exe = Join-Path (Join-Path $Dir 'bin') $PromptExeName
    if (Test-Path -LiteralPath $exe -PathType Leaf) {
        try {
            Remove-Item -LiteralPath $exe -Force
            Write-Step "Removed: $exe"
        } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
            Write-Warning "Cannot remove $exe (in use?)"
        }
    }
    $shellDir = Join-Path $Dir $ShellDirName
    if (Test-Path -LiteralPath $shellDir -PathType Container) {
        $init = Join-Path $shellDir $InitScriptName
        if (Test-Path -LiteralPath $init -PathType Leaf) { Remove-Item -LiteralPath $init -Force }
        if (@(Get-ChildItem -LiteralPath $shellDir -Force).Count -eq 0) {
            Remove-Item -LiteralPath $shellDir -Force
            Write-Step "Removed: $shellDir"
        } else {
            Write-Step "Kept (not empty): $shellDir"
        }
    }
}

# Removes the Unix command links, rusty-utils.exe, the alias script and bin\ (if empty).
function Remove-Utils([string]$Dir) {
    $bin = Join-Path $Dir 'bin'
    if (Test-Path -LiteralPath $bin -PathType Container) {
        $exe = Join-Path $bin 'rusty-utils.exe'
        $names = @()
        if (Test-Path -LiteralPath $exe -PathType Leaf) {
            try { $names = @(& $exe --list) } catch { $names = @() }
        }
        foreach ($n in (@($names) + 'rusty-utils')) {
            $file = Join-Path $bin "$n.exe"
            if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
            try {
                Remove-Item -LiteralPath $file -Force
            } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
                Write-Warning "Cannot remove $file (in use?)"
            }
        }
        if (@(Get-ChildItem -LiteralPath $bin -Force).Count -eq 0) {
            Remove-Item -LiteralPath $bin -Force
        }
        Write-Step "Unix commands removed: $bin"
    }
    $alias = Join-Path $Dir 'rusty-unix.ps1'
    if (Test-Path -LiteralPath $alias -PathType Leaf) { Remove-Item -LiteralPath $alias -Force }
}

function Remove-InstallFiles([string]$Dir) {
    if (-not (Test-Path -LiteralPath $Dir -PathType Container)) { return }
    foreach ($name in @('rterm.exe', 'rusty-config.exe', $LuauExeName, $ModsDllName, $UiDllName, 'uninstall.ps1')) {
        $file = Join-Path $Dir $name
        if (-not (Test-Path -LiteralPath $file -PathType Leaf)) { continue }
        try {
            Remove-Item -LiteralPath $file -Force
            Write-Step "Removed: $file"
        } catch [System.IO.IOException], [System.UnauthorizedAccessException] {
            Write-Warning "Cannot remove $file (in use?)"
        }
    }
    if (@(Get-ChildItem -LiteralPath $Dir -Force).Count -eq 0) {
        Remove-Item -LiteralPath $Dir -Force
        Write-Step "Removed: $Dir"
    } else {
        Write-Step "Kept (not empty): $Dir"
    }
}

Write-Host 'Removing Rusty'
Remove-ContextMenu
Remove-InstallDirValue $InstallDir
Remove-Shortcut (Join-Path ([Environment]::GetFolderPath('Programs')) 'Rusty.lnk')
Remove-Shortcut (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Rusty.lnk')
Remove-FromUserPath (Join-Path $InstallDir 'bin')
Remove-FromUserPath $InstallDir
Remove-PromptBlock
Remove-Prompt $InstallDir
Remove-Utils $InstallDir
Remove-InstallFiles $InstallDir
Write-Host 'Done.'
