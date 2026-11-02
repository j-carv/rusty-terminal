# rusty-unix.ps1: makes the Rusty Unix commands win over PowerShell's own names.
#
# Dot-source it in a PowerShell session (Windows PowerShell 5.1 or PowerShell 7):
#
#   . "$env:LOCALAPPDATA\Programs\Rusty\rusty-unix.ps1"
#
# PowerShell resolves a command name in this order: alias, function, cmdlet, then programs found
# in PATH. Aliases and functions therefore hide ls.exe, cat.exe, ... even when they come first
# in PATH. This script removes exactly the aliases and functions that clash with a Rusty
# command, for the current session only, and puts the Rusty bin folder first in PATH (so
# Windows' own sort.exe, find.exe and tree.com lose too). Nothing is written to disk.
#
#   Alias    Replaced cmdlet   Why it clashes
#   ls       Get-ChildItem     ls.exe
#   cat      Get-Content       cat.exe
#   cp       Copy-Item         cp.exe
#   mv       Move-Item         mv.exe
#   rm       Remove-Item       rm.exe
#   echo     Write-Output      echo.exe
#   sort     Sort-Object       sort.exe
#   tee      Tee-Object        tee.exe
#   pwd      Get-Location      pwd.exe
#   sleep    Start-Sleep       sleep.exe
#   diff     Compare-Object    diff.exe
#   clear    Clear-Host        clear.exe
#   mkdir    (function)        mkdir.exe
#
# Kept as they are: cd, cls, dir, type, copy, move, del, ... and every cmdlet (Get-ChildItem,
# Get-Content, ... still work by their full names).

$RustyAliases = @('ls', 'cat', 'cp', 'mv', 'rm', 'echo', 'sort', 'tee', 'pwd', 'sleep', 'diff', 'clear')
$RustyFunctions = @('mkdir')

foreach ($name in $RustyAliases) {
    if (Test-Path -LiteralPath "Alias:$name") {
        Remove-Item -LiteralPath "Alias:$name" -Force -ErrorAction SilentlyContinue
    }
}
foreach ($name in $RustyFunctions) {
    if (Test-Path -LiteralPath "Function:$name") {
        Remove-Item -LiteralPath "Function:$name" -Force -ErrorAction SilentlyContinue
    }
}

$RustyBin = Join-Path $PSScriptRoot 'bin'
if (Test-Path -LiteralPath $RustyBin -PathType Container) {
    $RustyRest = @($env:Path -split ';' | Where-Object { $_ -ne '' -and $_.TrimEnd('\') -ine $RustyBin.TrimEnd('\') })
    $env:Path = (@($RustyBin) + $RustyRest) -join ';'
}
Remove-Variable RustyAliases, RustyFunctions, RustyBin, RustyRest, name -ErrorAction SilentlyContinue
