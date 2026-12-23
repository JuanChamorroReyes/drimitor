# Declara en la cabecera del .exe la tabla LOAD_CONFIG de src/main.rs, para que Windows
# cargue las DLL solo desde System32. Falla si no puede: no se publica un .exe sin esto.
param([Parameter(Mandatory)][string]$Exe)
$ErrorActionPreference = 'Stop'
$path = (Resolve-Path $Exe).Path
$b = [IO.File]::ReadAllBytes($path)
$latin = [Text.Encoding]::GetEncoding(28591).GetString($b)
$mark = [string][char]0x40 + [char]1 + [char]0 + [char]0 + 'DRIMLOAD'
$at = $latin.IndexOf($mark, [StringComparison]::Ordinal)
if ($at -lt 0 -or $latin.IndexOf($mark, $at + 1, [StringComparison]::Ordinal) -ge 0) { throw 'LOAD_CONFIG no aparece exactamente una vez' }
if ([BitConverter]::ToUInt16($b, $at + 0x4E) -ne 0x800) { throw 'DependentLoadFlags inesperado' }
$pe = [BitConverter]::ToInt32($b, 0x3C)
if ([BitConverter]::ToUInt16($b, $pe + 24) -ne 0x20B) { throw 'No es un .exe de 64 bits' }
$rva = $null
$table = $pe + 24 + [BitConverter]::ToUInt16($b, $pe + 20)
for ($i = 0; $i -lt [BitConverter]::ToUInt16($b, $pe + 6); $i++) {
    $s = $table + 40 * $i
    $raw = [BitConverter]::ToInt32($b, $s + 20)
    if ($at -ge $raw -and $at -lt $raw + [BitConverter]::ToInt32($b, $s + 16)) { $rva = $at - $raw + [BitConverter]::ToInt32($b, $s + 12) }
}
if ($null -eq $rva) { throw 'LOAD_CONFIG esta fuera de las secciones' }
$entry = $pe + 24 + 112 + 8 * 10
[BitConverter]::GetBytes([int]$rva).CopyTo($b, $entry)
[BitConverter]::GetBytes([int]0x140).CopyTo($b, $entry + 4)
[IO.File]::WriteAllBytes($path, $b)
"Protegido: $Exe"
