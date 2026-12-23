# Comprueba que el .exe ignora las DLL falsas que alguien deje a su lado.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$dir = Join-Path ([IO.Path]::GetTempPath()) "drimitor-dll-$PID"
New-Item -ItemType Directory $dir | Out-Null
try {
    Copy-Item $Exe "$dir\drimitor.exe"
    foreach ($d in 'winhttp', 'pdh', 'dwmapi', 'uxtheme', 'userenv', 'opengl32', 'bcryptprimitives', 'nvml') { Set-Content "$dir\$d.dll" 'falsa' }
    $p = Start-Process "$dir\drimitor.exe" '--dump' -PassThru -WindowStyle Hidden
    $null = $p.Handle
    if (-not $p.WaitForExit(30000)) { $p.Kill(); throw 'No termino a tiempo' }
    if ($p.ExitCode -ne 0) { throw "Cargo una DLL de su carpeta (codigo $($p.ExitCode))" }
    'Correcto: ignora las DLL de su carpeta.'
} finally { Remove-Item $dir -Recurse -Force }
