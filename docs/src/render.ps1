# Renders docs/src/*.html to PNG with headless Edge, then to WebP with ffmpeg.
# Usage: Render-Docs.ps1 [-Name architecture]   (all when -Name is omitted)
param([string[]]$Name)
$ErrorActionPreference = "Stop"
$docs = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$src = Join-Path $docs "src"
$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") |
  Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $edge) { throw "Microsoft Edge not found" }
$profile = Join-Path $env:TEMP "mbp-docs-edge-profile"
$pages = Get-ChildItem $src -Filter *.html | Where-Object { -not $Name -or $_.BaseName -in $Name }
foreach ($page in $pages) {
  $size = switch ($page.BaseName) { "agent-guide" { "1200,720" } "hero" { "1600,900" } default { "1200,675" } }
  $png = Join-Path $env:TEMP "$($page.BaseName).png"
  $webp = Join-Path $docs "$($page.BaseName).webp"
  $url = ([uri]$page.FullName).AbsoluteUri
  Start-Process -FilePath $edge -ArgumentList @("--headless=new", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=2",
      "--window-size=$size", "--user-data-dir=`"$profile`"", "--screenshot=`"$png`"", "`"$url`"") -Wait -WindowStyle Hidden
  ffmpeg -hide_banner -v error -y -i $png -c:v libwebp -quality 82 -compression_level 6 $webp
  if ($LASTEXITCODE -ne 0) { throw "ffmpeg failed for $($page.Name)" }
  Remove-Item $png
  "{0,-16} -> {1} ({2:N0} KB)" -f $page.Name, (Split-Path -Leaf $webp), ((Get-Item $webp).Length / 1KB)
}
