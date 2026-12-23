$current = (Get-Content VERSION -Raw).Trim()
$month = (Get-Date).ToString('yyyy.MM', [Globalization.CultureInfo]::InvariantCulture)
$pattern = '^\d{4}\.(0[1-9]|1[0-2])\.\d+$'

if ($current -match $pattern -and $current.StartsWith("$month.")) {
    $next = "$month.$([int]$current.Split('.')[2] + 1)"
} else {
    $next = "$month.0"
}

Write-Host "Текущая версия:    $current"
Write-Host "Предлагаемая:      $next"
while ($true) {
    $answer = "$(Read-Host 'Enter - принять, s - оставить текущую, или введите свою')".Trim()
    if ($answer -eq '') { $new = $next }
    elseif ($answer -eq 's') { $new = $current }
    else { $new = $answer }
    if ($new -match $pattern) { break }
    Write-Host 'Формат: ГГГГ.ММ.N, например 2027.01.0'
}
[IO.File]::WriteAllText((Join-Path $PWD 'VERSION'), "$new`n")
Write-Host "Сборка версии $new"
