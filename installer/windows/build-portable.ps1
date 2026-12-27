param(
    [string]$Arch = "x64",
    [string]$Version = "0.2.0",
    [string]$Profile = "release",
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..")
$StageDir = Join-Path $RepoRoot "$OutDir\PyHornet-portable-$Arch"
$ZipPath = Join-Path $RepoRoot "$OutDir\PyHornet-$Version-portable-$Arch.zip"

if (Test-Path $StageDir) { Remove-Item $StageDir -Recurse -Force }
New-Item -ItemType Directory -Path (Join-Path $StageDir "cli") -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $StageDir "studio") -Force | Out-Null
New-Item -ItemType Directory -Path (Join-Path $StageDir "assets") -Force | Out-Null

$CliExe = Join-Path $RepoRoot "target\$Profile\pyhornet.exe"
if (!(Test-Path $CliExe)) {
    throw "Missing CLI binary at $CliExe. Build first with: cargo build -p pyhornet-cli --$Profile"
}
Copy-Item $CliExe (Join-Path $StageDir "cli\pyhornet.exe")

$StudioExe = Join-Path $RepoRoot "studio\src-tauri\target\$Profile\pyhornet-studio.exe"
if (Test-Path $StudioExe) {
    Copy-Item $StudioExe (Join-Path $StageDir "studio\pyhornet-studio.exe")
}

$ExecutorCandidates = @(
    (Join-Path $RepoRoot "studio\src-tauri\target\$Profile\executor.dll"),
    (Join-Path $RepoRoot "..\target\$Profile\executor.dll"),
    (Join-Path $RepoRoot "target\$Profile\executor.dll")
)
$ExecutorDll = $ExecutorCandidates | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($ExecutorDll) {
    Copy-Item $ExecutorDll (Join-Path $StageDir "cli\executor.dll")
    Copy-Item $ExecutorDll (Join-Path $StageDir "studio\executor.dll")
}

Copy-Item (Join-Path $RepoRoot "assets\icons\pyhornet.ico") (Join-Path $StageDir "assets\pyhornet.ico")
Copy-Item (Join-Path $RepoRoot "python-agent") (Join-Path $StageDir "python-agent") -Recurse
Copy-Item (Join-Path $RepoRoot "docs") (Join-Path $StageDir "docs") -Recurse
Copy-Item (Join-Path $RepoRoot "examples") (Join-Path $StageDir "examples") -Recurse
Copy-Item (Join-Path $RepoRoot "README.md") $StageDir
Copy-Item (Join-Path $RepoRoot "LICENSE") $StageDir

if (Test-Path $ZipPath) { Remove-Item $ZipPath -Force }
Compress-Archive -Path "$StageDir\*" -DestinationPath $ZipPath -Force

$Hash = (Get-FileHash $ZipPath -Algorithm SHA256).Hash
Set-Content -Path "$ZipPath.sha256" -Value "$Hash  $(Split-Path $ZipPath -Leaf)"
Write-Output "Built portable archive: $ZipPath"
Write-Output "SHA-256: $Hash"
