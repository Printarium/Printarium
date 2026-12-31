param([Parameter(Mandatory)][ValidatePattern('^\d+\.\d+\.\d+$')][string]$Version)

$ErrorActionPreference = 'Stop'
$hosted = $env:GITHUB_ACTIONS -eq 'true' -and $env:RUNNER_ENVIRONMENT -eq 'github-hosted'
$compiler = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'
if ($hosted -and !(Test-Path -LiteralPath $compiler)) {
    choco install innosetup --yes --no-progress
    if ($LASTEXITCODE) { throw 'Inno Setup installation failed' }
}

$dist = (Resolve-Path 'build/dist').Path
$name = "printarium-$Version-x86_64-pc-windows-msvc"
$work = Join-Path ([IO.Path]::GetTempPath()) ([guid]::NewGuid())
Expand-Archive -LiteralPath "$dist\$name.zip" -DestinationPath $work
& $compiler /Qp "/DRelease=$Version" "/DPayload=$work\$name" "/O$dist" "/F$name-setup" "$PSScriptRoot\printarium.iss"
if ($LASTEXITCODE) { throw 'Inno Setup compilation failed' }
if (!$hosted) { return }

function Invoke-PrintariumSetup([string]$File) {
    $result = Start-Process -FilePath $File -ArgumentList '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART' -WindowStyle Hidden -Wait -PassThru
    if ($result.ExitCode) { throw "$File failed with exit code $($result.ExitCode)" }
}

$app = Join-Path $env:LOCALAPPDATA 'Programs\Printarium'
if (Test-Path -LiteralPath $app) { throw "Installation directory already exists: $app" }
$before = [Environment]::GetEnvironmentVariable('Path', 'User')
Invoke-PrintariumSetup "$dist\$name-setup.exe"
try {
    $path = [Environment]::GetEnvironmentVariable('Path', 'User')
    if (($path -split ';') -notcontains $app) { throw 'Missing user Path entry' }
    python scripts/smoke.py "$app\prtm.exe"
    if ($LASTEXITCODE) { throw 'Installed CLI test failed' }
} finally {
    Invoke-PrintariumSetup "$app\unins000.exe"
}
if (Test-Path -LiteralPath "$app\prtm.exe") { throw 'CLI remains installed' }
if ([Environment]::GetEnvironmentVariable('Path', 'User') -cne $before) { throw 'User Path changed after uninstall' }
Write-Output 'Verified Windows setup and uninstall'
