param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]] $CargoArguments
)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$previousPath = $env:PATH
$previousCargo = $env:CARGO_HOME
$previousRustup = $env:RUSTUP_HOME
$previousLinker = $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER
Push-Location -LiteralPath $projectRoot
try {
    $localCargo = Join-Path $projectRoot '.tools\cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $localCargo) {
        $env:RUSTUP_HOME = Join-Path $projectRoot '.tools\rustup'
        $env:CARGO_HOME = Join-Path $projectRoot '.tools\cargo'
        $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
        $cargoCommand = $localCargo
        $compilerCommand = Join-Path $env:CARGO_HOME 'bin\rustc.exe'
    } else {
        $cargoCommand = (Get-Command cargo -ErrorAction Stop).Source
        $compilerCommand = (Get-Command rustc -ErrorAction Stop).Source
    }
    $compilerRoot = & $compilerCommand --print sysroot
    $compilerBin = Join-Path $compilerRoot 'bin'
    $targetBin = Join-Path $compilerRoot 'lib\rustlib\x86_64-pc-windows-gnu\bin'
    $gnuTools = Join-Path $targetBin 'self-contained'
    if (Test-Path -LiteralPath $gnuTools) {
        $env:PATH = "$gnuTools;$compilerBin;$env:PATH"
        $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = Join-Path $targetBin 'rust-lld.exe'
    }
    $llvmAr = Join-Path $targetBin 'llvm-ar.exe'
    if (Test-Path -LiteralPath $llvmAr) {
        # LLVM's archiver also implements dlltool, selected by executable name.
        # Unlike GNU dlltool, it does not require a separate assembler install.
        $llvmTools = Join-Path $projectRoot '.tools\llvm'
        New-Item -ItemType Directory -Path $llvmTools -Force | Out-Null
        $dlltool = Join-Path $llvmTools 'dlltool.exe'
        if (!(Test-Path -LiteralPath $dlltool) -or
            (Get-Item -LiteralPath $dlltool).Length -ne (Get-Item -LiteralPath $llvmAr).Length) {
            Copy-Item -LiteralPath $llvmAr -Destination $dlltool -Force
        }
        $env:PATH = "$llvmTools;$env:PATH"
    }
    & $cargoCommand @CargoArguments
    if ($LASTEXITCODE -ne 0) { throw "Cargo terminó con el código $LASTEXITCODE" }
} finally {
    $env:PATH = $previousPath
    $env:CARGO_HOME = $previousCargo
    $env:RUSTUP_HOME = $previousRustup
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = $previousLinker
    Pop-Location
}
