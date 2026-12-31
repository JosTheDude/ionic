# Installs ionic for the current user. No admin rights, no background service:
# that starts only when you run `ionic start`.
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$base = if ($env:IONIC_BASE) { "$env:IONIC_BASE/releases/latest" } else { '__APP_URL__/releases/latest' }
$dir = if ($env:IONIC_BIN) { $env:IONIC_BIN } else { Join-Path $env:LOCALAPPDATA 'Programs\ionic' }
$file = 'ionic-x86_64-pc-windows-gnu.zip'
$tmp = Join-Path ([IO.Path]::GetTempPath()) ([Guid]::NewGuid())
New-Item -ItemType Directory $tmp | Out-Null
try {
  Write-Host "Downloading $file"
  Invoke-WebRequest "$base/$file" -OutFile "$tmp\$file" -UseBasicParsing
  Invoke-WebRequest "$base/SHA256SUMS" -OutFile "$tmp\SHA256SUMS" -UseBasicParsing
  $want = Get-Content "$tmp\SHA256SUMS" | ForEach-Object { $p = $_ -split '\s+\*?'; if ($p[1] -eq $file) { $p[0] } }
  if (-not $want) { throw "No checksum listed for $file" }
  if ((Get-FileHash "$tmp\$file" -Algorithm SHA256).Hash -ne $want) { throw "Checksum doesn't match, so nothing was installed" }
  Expand-Archive "$tmp\$file" $tmp -Force

  # The Ionic Framework also has a command called ionic. Never replace one that isn't ours.
  $name = 'ionic'
  $other = Get-Command ionic -ErrorAction SilentlyContinue
  if ($other -and -not ((& $other.Source --help 2>$null) -match 'what your AI agents did without you')) {
    $name = 'ion'
    Write-Host "Another ionic is already at $($other.Source), so this one is installed as ion."
  }
  New-Item -ItemType Directory -Force $dir | Out-Null
  try { Copy-Item "$tmp\ionic.exe" "$dir\$name.exe" -Force }
  catch { throw "Ionic is running. Run '$name stop', then try again." }

  $path = [Environment]::GetEnvironmentVariable('Path', 'User')
  if (($path -split ';') -notcontains $dir) {
    [Environment]::SetEnvironmentVariable('Path', (@($path, $dir) | Where-Object { $_ }) -join ';', 'User')
    Write-Host 'Open a new terminal so the command is found.'
  }
  Write-Host "Installed $dir\$name.exe"
  Write-Host "Next: $name start    track in the background"
  Write-Host "      $name          see today"
} finally { Remove-Item -Recurse -Force $tmp }
