# Run from any PowerShell. All paths are local to this build process.
[CmdletBinding()]
param(
    [switch] $Offline,
    [switch] $Test,
    [switch] $Gnu,
    [switch] $Lint,
    [switch] $RefreshWeb,
    [int] $Jobs = 0
)

$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
$before = Get-Location
$oldPath = $env:PATH
$oldHome = $env:CARGO_HOME
$oldFxc = $env:GPUI_FXC_PATH
$oldSysroot = $env:SYSROOT
$oldToolchain = $env:RUSTUP_TOOLCHAIN
$oldFlags = $env:RUSTFLAGS
$oldEncoded = $env:CARGO_ENCODED_RUSTFLAGS
$oldCC = $env:CC

function Invoke-ConvoTool {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) {throw "$Program exited with code $LASTEXITCODE"}
}
try {
    Set-Location -LiteralPath $project
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
    if (!(Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw 'Install Rust (https://rustup.rs/) and the Windows C++ build tools first.'
    }
    if ($Gnu) { $env:RUSTUP_TOOLCHAIN = 'stable-x86_64-pc-windows-gnu' }
    $sysroot = rustc --print sysroot
    if ($LASTEXITCODE -ne 0) {throw 'A stable Rust toolchain is required.'}
    $env:SYSROOT = $sysroot
    # The optional private cache lets a build run offline alongside rust-analyzer.
    if (Test-Path -LiteralPath '.local\cache\config.toml') {
        $env:CARGO_HOME = "$project\.local\cache"
    }
    if ($sysroot -match 'windows-gnu' -and (Test-Path '.local\mingw64\bin\gcc.exe')) {
        $env:PATH = "$project\.local\mingw64\bin;$sysroot\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;$env:PATH"
    } elseif ($sysroot -match 'windows-gnu' -and (Test-Path -LiteralPath '.local\binutils\mingw64\bin\dlltool.exe')) {
        # Keep the installed MinGW C compiler for native crates (including
        # bundled SQLite), and use Rust's self-contained linker at the end.
        if (!$env:CC) { $env:CC = (Get-Command gcc.exe -ErrorAction Stop).Source }
        $binutils = Join-Path $project '.local\binutils\mingw64\bin'
        $env:PATH = "$binutils;$sysroot\lib\rustlib\x86_64-pc-windows-gnu\bin\self-contained;$env:PATH"
        if (!$env:RUSTFLAGS -and !$env:CARGO_ENCODED_RUSTFLAGS) {
            $dlltool = Join-Path $binutils 'dlltool.exe'
            if ($dlltool -match '\s') { $dlltool = 'dlltool.exe' }
            $env:RUSTFLAGS = "-C link-self-contained=yes -C dlltool=$dlltool"
        }
    }
    $env:PATH = "$sysroot\bin;$project\.local;$env:PATH"
    if (!$env:GPUI_FXC_PATH) {
        if (Test-Path -LiteralPath '.local\fxc.exe') {
            $env:GPUI_FXC_PATH = "$project\.local\fxc.exe"
        } elseif (Test-Path -LiteralPath '.local\sdk\fxc.exe') {
            $env:GPUI_FXC_PATH = "$project\.local\sdk\fxc.exe"
        } else {
            $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
            $fxc = Get-ChildItem "$sdk\*\x64\fxc.exe" -ErrorAction SilentlyContinue |
                Sort-Object FullName -Descending | Select-Object -First 1
            if ($fxc) {$env:GPUI_FXC_PATH = $fxc.FullName}
        }
    }
    $separator = [char]31
    $options = @()
    if ($oldEncoded) {
        $options += $oldEncoded.Split($separator)
    } elseif ($env:RUSTFLAGS) {
        $options += $env:RUSTFLAGS.Trim() -split '\s+'
    }
    $remaps = @(
        @($env:USERPROFILE, '/build/home'),
        @($env:CARGO_HOME, '/build/cargo'),
        @($env:TEMP, '/build/tmp'),
        @($project, '/build/convo')
    )
    foreach ($pair in $remaps) {
        if ($pair[0]) {
            $options += "--remap-path-prefix=$($pair[0])=$($pair[1])"
        }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $options -join $separator
    $flags = @('--release','--locked')
    if ($Offline) {$flags += '--offline'}
    if ($Jobs -gt 0) {$flags += @('--jobs', $Jobs.ToString())}
    if ($RefreshWeb) {
        Invoke-ConvoTool python @('scripts/pack_web.py')
        Invoke-ConvoTool python @('scripts/pack_manual.py')
    }
    if ($Lint) {
        Invoke-ConvoTool cargo @('fmt','--all','--','--check')
        Invoke-ConvoTool cargo (@('clippy') + $flags + @('--all-targets','--','-D','warnings'))
    }
    if ($Test) {Invoke-ConvoTool cargo (@('test') + $flags)}
    Invoke-ConvoTool cargo (@('build') + $flags)
    Write-Host "Ready: $project\target\release\convo.exe"
} finally {
    $env:PATH = $oldPath
    $env:CARGO_HOME = $oldHome
    $env:GPUI_FXC_PATH = $oldFxc
    $env:SYSROOT = $oldSysroot
    $env:RUSTUP_TOOLCHAIN = $oldToolchain
    $env:CC = $oldCC
    $env:RUSTFLAGS = $oldFlags
    $env:CARGO_ENCODED_RUSTFLAGS = $oldEncoded
    Set-Location -LiteralPath $before.Path
}
