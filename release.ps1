# Релиз release-tracker: бамп версии (version.ps1), коммит, пуш, тег.
# Запускайте через release.bat. После пуша тега GitHub Actions соберёт
# tracker.exe + i18n.json и опубликует релиз на GitHub.

Set-Location $PSScriptRoot
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Fail([string]$msg) {
    Write-Host $msg -ForegroundColor Red
    exit 1
}

function Invoke-Git([string[]]$GitArgs, [string]$Title) {
    $out = & git @GitArgs 2>&1 | Out-String
    if ($LASTEXITCODE -ne 0) {
        Fail "Ошибка на шаге '$Title':`n$($out.Trim())"
    }
    return $out.Trim()
}

if (-not (Test-Path '.git')) { Fail 'Не найден .git — запускайте из папки проекта.' }
if (-not (Test-Path 'VERSION')) { Fail 'Не найден файл VERSION.' }
if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Fail 'Git не найден в PATH.' }

$cur = (Get-Content VERSION -Raw).Trim()

# Последний релиз: GitHub API, иначе локальный тег
$dep = $null
$depDate = $null
$depSrc = $null
try {
    $r = Invoke-RestMethod `
        -Uri 'https://api.github.com/repos/Vidrimers/release-tracker/releases/latest' `
        -Headers @{ 'User-Agent' = 'release-tracker'; Accept = 'application/vnd.github+json' } `
        -TimeoutSec 10
    $dep = $r.tag_name
    if ($r.published_at) {
        $depDate = ([datetime]$r.published_at).ToLocalTime().ToString('dd.MM.yyyy')
    }
    $depSrc = 'GitHub'
}
catch {
    $tags = @(git tag --sort=-version:refname 2>$null | Where-Object { $_.Trim() })
    if ($tags.Count -gt 0) {
        $dep = $tags[0].Trim()
        $depSrc = 'локальный тег'
    }
}

$depLine = '—'
if ($dep) {
    $depLine = "$dep · $depSrc"
    if ($depDate) { $depLine += " · $depDate" }
}

$commitsSince = '—'
if ($dep) {
    $count = git rev-list --count "$dep..HEAD" 2>$null
    if ($LASTEXITCODE -eq 0 -and "$count".Trim()) { $commitsSince = "$count".Trim() }
}

Write-Host ''
Write-Host '=== release-tracker — релиз ==='
Write-Host ''
Write-Host ("  {0,-18}  {1}" -f 'Локальная версия', $cur)
Write-Host ("  {0,-18}  {1}" -f 'Последний релиз', $depLine)
Write-Host ("  {0,-18}  {1}" -f 'Новых коммитов', $commitsSince)
Write-Host ''

$recent = git log -5 --date=format:%d.%m.%Y --pretty=format:'%h|%ad|%s' 2>$null
if ($LASTEXITCODE -eq 0 -and $recent) {
    Write-Host '  Последние коммиты:'
    foreach ($line in @($recent)) {
        $p = $line -split '\|', 3
        if ($p.Count -eq 3) { Write-Host ('    {0}  {1}  {2}' -f $p[0], $p[1], $p[2]) }
    }
    Write-Host ''
}

$dirty = @(git status --porcelain 2>$null | Where-Object { $_.Trim() })
if ($dirty.Count -gt 0) {
    Write-Host ("  {0,-18}  {1} файл(ов) — попадут в коммит" -f 'Незакоммичено', $dirty.Count)
    Write-Host ''
}

# Бамп версии — интерактивно, существующим version.ps1
& "$PSScriptRoot\version.ps1"
$ver = (Get-Content VERSION -Raw).Trim()
if (-not $ver) { Fail 'VERSION пуст после обновления.' }

Write-Host ''
$dirty = @(git status --porcelain 2>$null | Where-Object { $_.Trim() })
if ($dirty.Count -eq 0) {
    Write-Host "Коммит не нужен — рабочее дерево чистое, версия $ver уже в репозитории." -ForegroundColor Yellow
}
else {
    $defMsg = "Release $ver"
    $msg = Read-Host "Сообщение коммита [$defMsg] (Enter — по умолчанию, Ctrl+C — отмена)"
    if (-not $msg) { $msg = $defMsg }

    Write-Host ''
    Write-Host 'Коммичу...' -ForegroundColor Cyan
    Invoke-Git @('add', '-A') 'git add' | Out-Null
    Invoke-Git @('commit', '-m', $msg) 'git commit' | Out-Null

    Write-Host 'Пушу...' -ForegroundColor Cyan
    Invoke-Git @('push') 'git push' | Out-Null
}

# Тег должен быть новым
git rev-parse --quiet --verify "refs/tags/$ver" > $null 2>&1
if ($LASTEXITCODE -eq 0) { Fail "Тег $ver уже существует — этот релиз, вероятно, уже опубликован." }

Write-Host "Помечаю тегом $ver..." -ForegroundColor Cyan
Invoke-Git @('tag', $ver) "git tag $ver" | Out-Null
Invoke-Git @('push', 'origin', $ver) "git push origin $ver" | Out-Null

Write-Host ''
Write-Host "Готово. GitHub Actions соберёт релиз ${ver}:" -ForegroundColor Green
Write-Host 'https://github.com/Vidrimers/release-tracker/releases'
