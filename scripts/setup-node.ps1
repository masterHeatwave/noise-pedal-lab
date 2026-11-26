# SPDX-License-Identifier: GPL-3.0-or-later
#
# Installs a private, portable Node.js (version from .nvmrc) into .tools\node
# for this project only, and enables the exact pnpm version from package.json.
#
# - Needs no admin rights.
# - Does not touch any system-wide or user-wide Node installation, npm
#   globals or PATH. Only terminals opened inside this project's VS Code
#   workspace use it (see "terminal.integrated.env.windows" in .vscode/settings.json).
#
# Run from the project root:
#   powershell -ExecutionPolicy Bypass -File scripts\setup-node.ps1

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'   # makes Invoke-WebRequest much faster
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$root = Split-Path -Parent $PSScriptRoot
$tools = Join-Path $root '.tools'
$nodeDir = Join-Path $tools 'node'

$major = (Get-Content (Join-Path $root '.nvmrc') -Raw).Trim().TrimStart('v')
Write-Host "Looking up the latest Node.js $major.x ..."
$index = Invoke-RestMethod 'https://nodejs.org/dist/index.json'
$release = $index | Where-Object { $_.version -like "v$major.*" } | Select-Object -First 1
if (-not $release) { throw "No Node.js release found for major version $major" }
$version = $release.version
$name = "node-$version-win-x64"

$existing = Join-Path $nodeDir 'node.exe'
if ((Test-Path $existing) -and ((& $existing --version) -eq $version)) {
    Write-Host "Node.js $version is already installed in .tools\node"
} else {
    New-Item -ItemType Directory -Force -Path $tools | Out-Null
    $zip = Join-Path $tools "$name.zip"
    Write-Host "Downloading $name.zip ..."
    Invoke-WebRequest "https://nodejs.org/dist/$version/$name.zip" -OutFile $zip -UseBasicParsing

    Write-Host 'Verifying checksum ...'
    $sums = (Invoke-WebRequest "https://nodejs.org/dist/$version/SHASUMS256.txt" -UseBasicParsing).Content
    $line = ($sums -split "`n") | Where-Object { $_ -match "  $name\.zip$" } | Select-Object -First 1
    if (-not $line) { throw "Checksum for $name.zip not found" }
    $expected = ($line -split '\s+')[0].ToLower()
    $actual = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
    if ($expected -ne $actual) { throw "Checksum mismatch for $name.zip" }

    Write-Host 'Extracting ...'
    if (Test-Path $nodeDir) { Remove-Item $nodeDir -Recurse -Force }
    Expand-Archive $zip -DestinationPath $tools -Force
    Rename-Item (Join-Path $tools $name) 'node'
    Remove-Item $zip
}

# Enable pnpm (the exact version pinned in package.json "packageManager")
# with shims placed inside .tools\node, not in the global npm folder.
$env:COREPACK_ENABLE_DOWNLOAD_PROMPT = '0'
$env:Path = "$nodeDir;$env:Path"
& (Join-Path $nodeDir 'corepack.cmd') enable --install-directory $nodeDir pnpm
$pnpmVersion = & (Join-Path $nodeDir 'pnpm.cmd') --version

Write-Host ''
Write-Host "Done: Node.js $version and pnpm $pnpmVersion in .tools\node (this project only)."
Write-Host 'Close this terminal and open a new one in VS Code; then "node -v" will show the project version here,'
Write-Host 'while the rest of your PC keeps using your normal Node.js.'
