# comfy-preflight.ps1 - pre-flight check for the NexusVL ComfyUI episode runner.
#
# Validates everything the night run depends on BEFORE launching the app:
#   1. ComfyUI reachable at the configured URL (GET /system_stats).
#   2. Episode folder: numbered frames, H3_prompts_*.md, prompt coverage.
#   3. VIDEO_NEW inventory: clip-shaped mp4s vs strays (strays are ignored
#      by the runner - reported for awareness only).
#   4. _meta sidecars consistency for already-done clips.
#
# Usage:
#   powershell -File scripts\comfy-preflight.ps1 -EpisodeDir "F:\CONTENT\DAvinci\Vi\1x01"
#   powershell -File scripts\comfy-preflight.ps1 -EpisodeDir "..." -ComfyUrl "http://127.0.0.1:8188" -Variants 3
#
# Exit code 0 = ready (warnings allowed), 1 = blocker found.
# NOTE: ASCII-only on purpose - Windows PowerShell 5.1 misreads UTF-8
# scripts without BOM.

param(
    [Parameter(Mandatory=$true)][string]$EpisodeDir,
    [string]$ComfyUrl = "http://127.0.0.1:8188",
    [int]$Variants = 3
)

$ErrorActionPreference = "Continue"
$fail = $false
function Step($msg) { Write-Host "`n=== $msg ===" -ForegroundColor Cyan }
function Ok($msg)   { Write-Host "  OK   $msg" -ForegroundColor Green }
function Warn($msg) { Write-Host "  WARN $msg" -ForegroundColor Yellow }
function Bad($msg)  { Write-Host "  FAIL $msg" -ForegroundColor Red; $script:fail = $true }

# ---------- 1. ComfyUI ----------
Step "ComfyUI @ $ComfyUrl"
try {
    $stats = Invoke-RestMethod -Uri "$ComfyUrl/system_stats" -TimeoutSec 5
    Ok "reachable (ComfyUI $($stats.system.comfyui_version))"
    if ($stats.devices) {
        foreach ($d in $stats.devices) {
            Write-Host ("       device: {0} {1} - {2} MiB free / {3} MiB total" -f `
                $d.name, $d.type, [math]::Round($d.vram_free/1MB), [math]::Round($d.vram_total/1MB))
        }
    }
    $q = Invoke-RestMethod -Uri "$ComfyUrl/queue" -TimeoutSec 5
    $running = @($q.queue_running).Count
    $pending = @($q.queue_pending).Count
    if ($running -or $pending) { Warn "queue not empty: $running running / $pending pending - runner will wait politely" }
    else { Ok "queue empty" }
} catch {
    Bad "ComfyUI not reachable at $ComfyUrl - start it first: python_embeded\python.exe -s ComfyUI\main.py --windows-standalone-build --enable-manager"
}

# ---------- 2. Episode folder ----------
Step "Episode dir: $EpisodeDir"
if (-not (Test-Path $EpisodeDir)) { Bad "folder does not exist"; exit 1 }

$frames = Get-ChildItem $EpisodeDir -File -Filter *.png |
    Where-Object { $_.BaseName -match '^\d+$' } |
    Sort-Object { [int]$_.BaseName }
if ($frames.Count -lt 2) { Bad "need >=2 numbered frames, found $($frames.Count)" }
else { Ok "$($frames.Count) numbered frames ($($frames[0].BaseName) .. $($frames[-1].BaseName))" }

$refs = Get-ChildItem $EpisodeDir -File -Filter 'ref*.png' -ErrorAction SilentlyContinue
if ($refs) { Ok "$($refs.Count) ref*.png ignored by design" }

$pairs = [math]::Max(0, $frames.Count - 1)
$pairsWithPrompt = 0

$md = Get-ChildItem $EpisodeDir -File -Filter 'H3_prompts_*.md' |
    Where-Object { $_.Name -eq "H3_prompts_$(Split-Path $EpisodeDir -Leaf).md" } |
    Select-Object -First 1
if (-not $md) {
    $md = Get-ChildItem $EpisodeDir -File -Filter 'H3_prompts_*.md' | Sort-Object Name | Select-Object -First 1
}
if (-not $md) { Bad "no H3_prompts_*.md found - prompts required" }
else {
    $text = Get-Content $md.FullName -Raw -Encoding UTF8
    $blocks = ([regex]::Matches($text, '(?m)^### ')).Count
    # pair header: "### N. frames AAA -> BBB . `x.png` -> `y.png`" (arrow/ middot are non-ASCII, matched loosely)
    $pairsWithPrompt = ([regex]::Matches($text, '(?m)^###\s+\d+\.\s+frames\s+\d+\s*\S\s*\d+\s*\S\s*`[^`]+`\s*\S\s*`[^`]+`')).Count
    Ok "prompts file: $($md.Name) - $blocks '### ' blocks, $pairsWithPrompt pair headers"
    if ($pairsWithPrompt -lt $pairs) { Warn "$($pairs - $pairsWithPrompt) pairs have no prompt (will be skipped)" }
    if ($pairsWithPrompt -gt $pairs) { Warn "more prompt blocks ($pairsWithPrompt) than frame pairs ($pairs)" }
}

# ---------- 3. VIDEO_NEW ----------
Step "Output dir: $EpisodeDir\VIDEO_NEW"
$outDir = Join-Path $EpisodeDir "VIDEO_NEW"
$clipRe = '^\d+-\d+_v\d+\.mp4$'
$doneClips = 0
if (Test-Path $outDir) {
    $all = Get-ChildItem $outDir -File -Filter *.mp4
    $clips = @($all | Where-Object { $_.Name -match $clipRe -and $_.Length -gt 100000 })
    $strays = @($all | Where-Object { $_.Name -notmatch $clipRe -or $_.Length -le 100000 })
    $doneClips = $clips.Count
    Ok "$($clips.Count) done clips, $($strays.Count) stray/small mp4 (ignored by runner)"
    if ($strays.Count) {
        $strays | Select-Object -First 5 | ForEach-Object { Write-Host "       stray: $($_.Name) ($([math]::Round($_.Length/1KB)) KB)" }
    }
} else {
    Warn "VIDEO_NEW does not exist yet - will be created"
}
$expected = [math]::Max(0, $pairsWithPrompt * $Variants)
$remaining = [math]::Max(0, $expected - $doneClips)
Write-Host "  estimate: $remaining clips to generate (variants=$Variants, pairs-with-prompt=$pairsWithPrompt)"

# ---------- 4. _meta consistency ----------
Step "_meta sidecars"
$metaDir = Join-Path $outDir "_meta"
if (Test-Path $metaDir) {
    $metas = @(Get-ChildItem $metaDir -File -Filter *.json)
    $bad = 0
    foreach ($m in $metas) {
        try {
            $j = Get-Content $m.FullName -Raw -Encoding UTF8 | ConvertFrom-Json
            if ($null -eq $j.seed) { $bad++ }
        } catch { $bad++ }
    }
    if ($bad) { Warn "$bad of $($metas.Count) _meta files unreadable/missing seed" }
    else { Ok "$($metas.Count) _meta sidecars parse cleanly" }
} else { Ok "no _meta yet (fresh run)" }

# ---------- verdict ----------
Step "Verdict"
if ($fail) { Write-Host "NOT READY - fix FAIL items above" -ForegroundColor Red; exit 1 }
Write-Host "READY - start ComfyUI, then run the episode from the Generate tab." -ForegroundColor Green
exit 0
