param([switch]$Package)
$ErrorActionPreference = 'Stop'
$taskRoot = Split-Path -Parent $PSScriptRoot
$taskRuntime = Join-Path $taskRoot 'runtime'
$taskDll = Join-Path $taskRuntime 'libmpv-2.dll'
$taskUrl = 'https://github.com/mpv-player/mpv/releases/download/git-release/libmpv-v0.42.0-dev-gaf46702b0-49878820951-x86_64-w64-mingw32-lgpl.zip'
$taskExpected = 'a2718f3cda5ccfc8e1d3a1ce125d57747eed54e775401678c16a0a4860651b43'
if (-not (Test-Path -LiteralPath $taskDll)) {
    $taskDownload = Join-Path $taskRoot '.tools\video'
    New-Item -ItemType Directory -Path $taskDownload,$taskRuntime -Force | Out-Null
    $taskZip = Join-Path $taskDownload 'libmpv.zip'
    Invoke-WebRequest -Uri $taskUrl -OutFile $taskZip
    if ((Get-FileHash -LiteralPath $taskZip -Algorithm SHA256).Hash -ne $taskExpected) {
        throw 'El SHA-256 de libmpv no coincide; no se instalará el motor.'
    }
    $taskExtract = Join-Path $taskDownload 'libmpv'
    Expand-Archive -LiteralPath $taskZip -DestinationPath $taskExtract -Force
    foreach ($taskFile in 'libmpv-2.dll','LICENSE.LGPL','build-details.md') {
        Copy-Item -LiteralPath (Join-Path $taskExtract $taskFile) -Destination $taskRuntime -Force
    }
}
if ($Package) {
    $taskDestination = Join-Path $taskRoot 'target\release\runtime'
    New-Item -ItemType Directory -Path $taskDestination -Force | Out-Null
    foreach ($taskFile in 'libmpv-2.dll','LICENSE.LGPL','build-details.md','NOTICE.md') {
        Copy-Item -LiteralPath (Join-Path $taskRuntime $taskFile) -Destination $taskDestination -Force
    }
    Write-Output "Motor de video empaquetado en $taskDestination"
} else {
    Write-Output "Motor de video disponible en $taskRuntime"
}
