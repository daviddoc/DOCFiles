# Compila `crates/app-ui/src/sombras.hlsl` con el compilador de Microsoft, que viene con el SDK de Windows, y deja `vs.bin` y `ps.bin`.
# Con -comprobar, no los toca: dice si estan al dia y, si no, los escribe en base 64.
param([switch]$comprobar)
$fxc = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\fxc.exe" | Sort-Object FullName | Select-Object -Last 1
$src = Join-Path $PSScriptRoot '..\crates\app-ui\src'
foreach ($n in 'vs', 'ps') {
  & $fxc.FullName /nologo /O3 /Qstrip_debug /Qstrip_reflect /T "${n}_4_0" /E $n /Fo "$env:TEMP\$n.bin" "$src\sombras.hlsl" | Out-Null
  $b = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$env:TEMP\$n.bin"))
  if (-not $comprobar) { Copy-Item "$env:TEMP\$n.bin" $src -Force }
  elseif ($b -eq [Convert]::ToBase64String([IO.File]::ReadAllBytes("$src\$n.bin"))) { "$n.bin esta al dia" } else { "SOMBRA $n $b" }
}
