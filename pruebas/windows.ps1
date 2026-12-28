# Abre DOCFiles en el escritorio del servidor de compilacion, lo maneja con el raton y comprueba lo que queda en el disco.
# El servidor no tiene tarjeta grafica: dibuja el Direct3D 11 por software de Windows, como en una maquina virtual.
$modo = 'dx'
$ErrorActionPreference = 'Stop'
$out = New-Item -ItemType Directory -Force "salida\$modo"
$dir = New-Item -ItemType Directory -Force "C:\prueba-$modo"
Copy-Item target\release\docfiles.exe $dir
New-Item -ItemType File -Force "$dir\portable.flag" | Out-Null
# Casi todo se prueba en columnas; las demas vistas, al final.
Set-Content "$dir\sesion.toml" "[ajustes]`nvista = `"columnas`"" -Encoding ascii

$a = New-Item -ItemType Directory -Force "C:\datos-$modo\A"; $b = New-Item -ItemType Directory -Force "C:\datos-$modo\B"
Set-Content "$a\Año 2026.txt" 'hola'; Set-Content "$a\notas.txt" 'dos'

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class U {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, int x, int y, uint d, IntPtr e);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool r);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, ref Q r);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  public struct P { public int X, Y; }
  public struct Q { public int L, T, W, H; }
  public static void Click(int x, int y) { SetCursorPos(x, y); Thread.Sleep(150); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(60); mouse_event(4,0,0,0,IntPtr.Zero); Thread.Sleep(400); }
  public static void Drag(int x, int y, int u, int v) {
    SetCursorPos(x, y); Thread.Sleep(300); mouse_event(2,0,0,0,IntPtr.Zero); Thread.Sleep(200);
    for (int i = 1; i <= 30; i++) { SetCursorPos(x + (u-x)*i/30, y + (v-y)*i/30); mouse_event(1,0,0,0,IntPtr.Zero); Thread.Sleep(30); }
    Thread.Sleep(600);
  }
  public static void Up() { mouse_event(4,0,0,0,IntPtr.Zero); Thread.Sleep(1500); }
}
'@
[U]::SetProcessDPIAware() | Out-Null
function Foto($n) {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height
  [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save("$out\$n.png")
}
$fallos = @()
# Del primer fallo se deja la pantalla en el registro, en base 64, y lo que haya dicho el programa.
function Contar([switch]$solo) {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object System.Drawing.Bitmap $s.Width, $s.Height; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $m = New-Object IO.MemoryStream; $i.Save($m, [System.Drawing.Imaging.ImageFormat]::Jpeg)
  "PANTALLA $([Convert]::ToBase64String($m.ToArray()))"
  if ($solo) { return }
  $p.Refresh(); "Cerrado: $($p.HasExited) $($p.ExitCode), responde: $($p.Responding)"
  Get-Content "$dir\error.txt", "$out\error.txt" -Encoding utf8 -ErrorAction SilentlyContinue
  Start-Sleep 5
  Get-WinEvent -FilterHashtable @{ LogName = 'Application'; StartTime = (Get-Date).AddMinutes(-10) } -ErrorAction SilentlyContinue | Where-Object Message -match 'docfiles' | Select-Object -First 3 | ForEach-Object Message
}
function Comprobar($que, $bien) { if ($bien) { "OK    $que" } else { "FALLO $que"; if (-not $script:fallos) { Contar }; $script:fallos += $que } }

$s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
"Pantalla: $($s.Width)x$($s.Height)"
$p = Start-Process "$dir\docfiles.exe" "C:\datos-$modo" -PassThru -RedirectStandardError "$out\error.txt"
Start-Sleep 6
if ($p.HasExited) { Get-Content "$out\error.txt"; throw "El programa se ha cerrado: $($p.ExitCode)" }
$h = $p.MainWindowHandle
[U]::MoveWindow($h, 0, 0, 700, 600, $true) | Out-Null
explorer.exe $b; Start-Sleep 5
$ex = (New-Object -ComObject Shell.Application).Windows() | Select-Object -First 1
$ex.Left = 700; $ex.Top = 0; $ex.Width = $s.Width - 700; $ex.Height = 600
[U]::SetForegroundWindow($h) | Out-Null
Start-Sleep 1
$o = New-Object U+P; [U]::ClientToScreen($h, [ref]$o) | Out-Null
"Origen de la ventana: $($o.X),$($o.Y)"
function Teclas($t) { [U]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 400; [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 1500 }
function X($x) { $o.X + $x }; function Y($y) { $o.Y + $y }

# Barra lateral 210, botones 36, pestanas 30, ruta 26, filas de 22.
[U]::Click((X 300), (Y 103)); Foto '1-carpeta-A'
[U]::Drag((X 500), (Y 103), ($s.Width - 80), 450); Foto '2-hacia-el-explorador'; [U]::Up()
Comprobar 'Enviar al Explorador' (Test-Path "$b\Año 2026.txt")
Comprobar 'El original sigue en su sitio' (Test-Path "$a\Año 2026.txt")
Foto '3-despues'
# Dentro de la ventana: notas.txt a la carpeta B de la primera columna.
[U]::SetForegroundWindow($h) | Out-Null
[U]::Drag((X 500), (Y 125), (X 300), (Y 125)); Foto '4-dentro'; [U]::Up(); Foto '4-menu'
Teclas 'c'
Comprobar 'Arrastrar dentro de la ventana' (Test-Path "$b\notas.txt")
# Del Explorador a la ventana, con un archivo nuevo.
Remove-Item "$b\*"; Set-Content "$b\vuelta.txt" 'v'; Start-Sleep 2
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$c = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), 'vuelta.txt'
$r = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$ex.HWND).FindFirst('Descendants', $c)
if (-not $r) { $c = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::NameProperty), 'vuelta'; $r = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$ex.HWND).FindFirst('Descendants', $c) }
$q = $r.Current.BoundingRectangle
[U]::Drag([int]($q.X + 20), [int]($q.Y + $q.Height / 2), (X 500), (Y 400)); Foto '5-desde-el-explorador'; [U]::Up()
Teclas 'c'
Comprobar 'Recibir del Explorador' (Test-Path "$a\vuelta.txt")
# Con el teclado, sobre vuelta.txt, el ultimo de la carpeta A.
[U]::Click((X 300), (Y 103)); Teclas '{RIGHT}{END}'
Teclas '{F2}'; Teclas 'cambiada{ENTER}'
Comprobar 'Renombrar' ((Test-Path "$a\cambiada.txt") -and -not (Test-Path "$a\vuelta.txt"))
Teclas '{DEL}'; Start-Sleep 2
Comprobar 'Papelera' (-not (Test-Path "$a\cambiada.txt"))
Teclas '^z'; Start-Sleep 3
Comprobar 'Deshacer la papelera' (Test-Path "$a\cambiada.txt")
Teclas '^n'; Teclas 'nueva/dentro.md{ENTER}'
Comprobar 'Crear con carpeta' (Test-Path "$a\nueva\dentro.md")
Teclas '^z'; Start-Sleep 3
Comprobar 'Deshacer lo creado' (-not (Test-Path "$a\nueva"))
# Portapapeles, con otros programas y dentro.
[U]::Click((X 300), (Y 103)); Teclas '{RIGHT}{END}^c'
Comprobar 'Copiar para otros programas' ([System.Windows.Forms.Clipboard]::GetFileDropList() -match 'notas.txt')
Teclas '{LEFT}{DOWN}'
Teclas '{RIGHT}'
$l = New-Object System.Collections.Specialized.StringCollection; $l.Add("$a\cambiada.txt") | Out-Null
[System.Windows.Forms.Clipboard]::SetFileDropList($l); Teclas '^v'
Comprobar 'Pegar lo de otro programa' ((Test-Path "$b\cambiada.txt") -and (Test-Path "$a\cambiada.txt"))
[System.Windows.Forms.Clipboard]::SetImage((New-Object System.Drawing.Bitmap 40, 30)); Teclas '^v'
$png = Get-ChildItem "$b\paste_*.png"
Comprobar 'Pegar una imagen' ($png -and ([System.Drawing.Image]::FromFile($png[0].FullName)).Width -eq 40)
[U]::Click((X 300), (Y 103)); Teclas '{RIGHT}{END}^x'; Teclas '{LEFT}{DOWN}'; Teclas '{RIGHT}^v'
Comprobar 'Cortar y pegar' ((Test-Path "$b\notas.txt") -and -not (Test-Path "$a\notas.txt"))
# Filtro y paleta: en B quedan notas.txt, cambiada.txt y la imagen pegada.
$antes = (Get-ChildItem $b).Count
Teclas 'NOTAS'; Foto '6-filtro'
Teclas '^k'; Teclas 'papelera'; Foto '6-paleta'; Teclas '{ENTER}'; Start-Sleep 2
Comprobar 'Filtro y paleta de ordenes' (-not (Test-Path "$b\notas.txt") -and (Get-ChildItem $b).Count -eq $antes - 1)
Teclas '{ESC}'; Teclas '^z'; Start-Sleep 3
# Buscar desde C:\datos y ver el resultado en su carpeta: si ha ido, crear algo lo deja alli.
New-Item -ItemType Directory "$a\hondo\mas" -Force | Out-Null; Set-Content "$a\hondo\mas\Reunión.md" 'x'
Teclas '{LEFT}'; Teclas '^f'; Teclas 'reunion'; Start-Sleep 1; Foto '6-buscar'; Teclas '^{ENTER}'; Teclas '^n'; Teclas 'aqui.txt{ENTER}'
Comprobar 'Buscar en subcarpetas' (Test-Path "$a\hondo\mas\aqui.txt")
Comprobar 'Carpetas frecuentes' ((Test-Path "$dir\frecuentes.txt") -and (Select-String -Quiet 'hondo' "$dir\frecuentes.txt"))
# Copiar y pegar sin salir del buscador, con la vista previa puesta.
(New-Object System.Drawing.Bitmap 400, 300).Save("$a\hondo\foto.png")
Teclas '^p'; Teclas 'datos'; Teclas '{ENTER}'; Teclas '^f'; Teclas 'foto.png'; Teclas '{TAB}'; Teclas ' '; Teclas '^c'; Foto '7-vista'
Teclas '^a'; Teclas 'mas'; Teclas '^v'; Start-Sleep 2; Foto '7-pegado'
Comprobar 'Copiar y pegar en el buscador' ((Test-Path "$a\hondo\mas\foto.png") -and (Test-Path "$a\hondo\foto.png"))
Teclas '{ESC}'
# La red: una carpeta compartida de Windows y un FTP, con lo que se copia de uno a otro.
Teclas '^l'; Teclas '\\localhost\docfiles{ENTER}'; Start-Sleep 2; Teclas '{HOME}'; Foto '8-compartida'; Teclas '^c'
Remove-Item ftp-prueba\a\* -Recurse -Force -ErrorAction SilentlyContinue
Teclas '^l'; Teclas 'ftp://ana:clave@127.0.0.1:2123{ENTER}'; Start-Sleep 3; Teclas '^v'; Start-Sleep 3; Foto '8-ftp'
Comprobar 'De una carpeta compartida a un FTP' ((Get-Content ftp-prueba\a\hola.txt -ErrorAction SilentlyContinue) -eq 'hola')
Teclas '{HOME}'; Teclas '^c'; Teclas '^l'; Teclas "$b{ENTER}"; Start-Sleep 1; Teclas '^v'; Start-Sleep 3
Comprobar 'De un FTP al disco' ((Get-Content "$b\hola.txt" -ErrorAction SilentlyContinue) -eq 'hola')
Teclas '^l'; Teclas 'ftps://ana:clave@127.0.0.1:2124{ENTER}'; Start-Sleep 3; Foto '8-certificado'; Teclas '{ESC}'
# Dentro de un comprimido: sacar pegando, y sacar para otro programa.
$z = Join-Path (Resolve-Path pruebas\muestras) 'varias.zip'
Teclas '^l'; Teclas "comprimido:$z{ENTER}"; Start-Sleep 1; Teclas '{HOME}'; Teclas '{DOWN}'; Teclas '^c'; Start-Sleep 2; Foto '9-comprimido'
$fuera = [System.Windows.Forms.Clipboard]::GetFileDropList()
Comprobar 'De un comprimido a otro programa' ($fuera.Count -eq 1 -and (Get-Content $fuera[0]).Count -eq 300)
Teclas '^l'; Teclas "$b{ENTER}"; Start-Sleep 1; Teclas '^v'; Start-Sleep 2
Comprobar 'De un comprimido al disco' ((Get-Content "$b\f1.txt" -ErrorAction SilentlyContinue).Count -eq 300)
# Renombrar en bloque: todos los de la carpeta, y deshacerlo de una vez.
New-Item -ItemType Directory "$a\bloque" -Force | Out-Null; 1..12 | ForEach-Object { Set-Content "$a\bloque\IMG_$_.txt" $_ }
Teclas '^l'; Teclas "$a\bloque{ENTER}"; Start-Sleep 1; Teclas '+{F2}'; Teclas 'img_{TAB}foto '; Foto '9-bloque'; Teclas '^{ENTER}'; Start-Sleep 2
Comprobar 'Renombrar en bloque' ((Get-ChildItem "$a\bloque\foto *.txt").Count -eq 12 -and (Get-Content "$a\bloque\foto 7.txt") -eq '7')
Teclas '^z'; Start-Sleep 3
Comprobar 'Deshacer el bloque' ((Get-ChildItem "$a\bloque\IMG_*.txt").Count -eq 12)
# El icono del programa: azul claro arriba en el centro, blanco en la carpeta.
$ico = [System.Drawing.Icon]::ExtractAssociatedIcon("$pwd\target\release\docfiles.exe").ToBitmap(); $c = $ico.GetPixel(16, 6)
Comprobar "Icono ($c)" ([math]::Abs($c.R - 38) -lt 12 -and [math]::Abs($c.G - 170) -lt 12 -and [math]::Abs($c.B - 231) -lt 12 -and $c.A -gt 200)
# Un video de rojo, verde y azul, un segundo cada uno: tienen que verse los tres en su orden.
if (Test-Path "$env:windir\System32\mfplat.dll") {
  New-Item -ItemType Directory "$a\video" -Force | Out-Null; Copy-Item pruebas\muestras\colores.mp4 "$a\video"
  Teclas '^l'; Teclas "$a\video{ENTER}"; Start-Sleep 1; Teclas '{HOME}'; Teclas ' '; Start-Sleep 2; Foto '9-video'
  $visto = ''; $pto = New-Object System.Drawing.Bitmap 1, 1; $lapiz = [System.Drawing.Graphics]::FromImage($pto)
  [System.Windows.Forms.SendKeys]::SendWait('^ '); $t = [Diagnostics.Stopwatch]::StartNew()
  $q = New-Object U+Q; [U]::GetClientRect($h, [ref]$q) | Out-Null
  while ($t.ElapsedMilliseconds -lt 7000) {
    $lapiz.CopyFromScreen((X ([int]($q.W / 2 + 60))), (Y ([int]($q.H / 2 - 40))), 0, 0, $pto.Size); $c = $pto.GetPixel(0, 0)
    $l = if ($c.R -gt 200 -and $c.G -lt 60) { 'R' } elseif ($c.G -gt 200 -and $c.R -lt 60) { 'V' } elseif ($c.B -gt 200 -and $c.R -lt 60) { 'A' } else { '' }
    if ($l -and -not $visto.EndsWith($l)) { $visto += $l; "  $l a los $($t.ElapsedMilliseconds) ms" }
    Start-Sleep -Milliseconds 20
  }
  Foto '9-video-final'
  Comprobar "Reproducir un video ($visto)" ($visto -match 'RVA$')
  Teclas ' '; $p.Refresh(); "Memoria privada tras un video: $([int]($p.PrivateMemorySize64 / 1MB)) MB"
  foreach ($i in 1..6) { Teclas '{LEFT}'; Teclas '{RIGHT}'; Teclas '^ ' }
  Teclas '{LEFT}'; Start-Sleep 2; $p.Refresh(); "Memoria privada tras siete: $([int]($p.PrivateMemorySize64 / 1MB)) MB"
} else { 'Este Windows no trae Media Foundation' }
# Las demas vistas: desplegar una carpeta y renombrar dentro, la lista y los iconos con miniaturas.
New-Item -ItemType Directory "$a\vistas\sub" -Force | Out-Null; Set-Content "$a\vistas\sub\x.txt" 'x'; Set-Content "$a\vistas\hoja.txt" 'h'
$foto = New-Object System.Drawing.Bitmap 1200, 800; [System.Drawing.Graphics]::FromImage($foto).Clear([System.Drawing.Color]::Red); $foto.Save("$a\vistas\roja.png")
Copy-Item pruebas\muestras\hoja.pdf "$a\vistas"
Teclas '^l'; Teclas "$a\vistas{ENTER}"; Start-Sleep 1; Teclas '^3'; Teclas '{HOME}'; Teclas '{RIGHT}'; Teclas '{RIGHT}'; Teclas '{F2}'; Teclas 'y{ENTER}'; Foto '9-detallada'
Comprobar 'Renombrar dentro de una carpeta desplegada' ((Test-Path "$a\vistas\sub\y.txt") -and -not (Test-Path "$a\vistas\sub\x.txt"))
Teclas '^2'; Foto '9-lista'; Teclas '^1'; Start-Sleep 3; Foto '9-iconos'
$rojos = 0; $i = [System.Drawing.Image]::FromFile("$(Resolve-Path $out)\9-iconos.png")
for ($m = 210; $m -lt 700; $m += 6) { for ($n = 100; $n -lt 560; $n += 6) { $c = $i.GetPixel((X $m), (Y $n)); if ($c.R -gt 240 -and $c.G -lt 15 -and $c.B -lt 15) { $rojos++ } } }
$i.Dispose()
Comprobar "Miniaturas ($rojos)" ($rojos -gt 40)
$p.Refresh(); "Memoria privada en iconos: $([int]($p.PrivateMemorySize64 / 1MB)) MB"
# Comparar dos carpetas y dejarlas iguales.
New-Item -ItemType Directory "$a\s\origen\sub", "$a\s\destino\vieja" -Force | Out-Null
Set-Content "$a\s\origen\sub\nuevo.txt" 'n'; Set-Content "$a\s\origen\cambia.txt" 'despues'; Set-Content "$a\s\destino\cambia.txt" 'antes, y mas largo'; Set-Content "$a\s\destino\vieja\sobra.txt" 's'
(Get-Item "$a\s\destino\cambia.txt").LastWriteTime = (Get-Date).AddDays(-3)
Teclas '^l'; Teclas "$a\s\origen{ENTER}"; Teclas '^\'; Teclas '^l'; Teclas "$a\s\destino{ENTER}"; Teclas '{TAB}'; Teclas '^d'; Teclas 'e'; Foto '9-comparar'
Teclas '^{ENTER}'; Foto '9-confirmar'; Teclas '{ENTER}'; Start-Sleep 3; Foto '9-sincronizado'
Comprobar 'Informe guardado solo' ((Get-ChildItem "$dir\informes" -Filter '*destino.md' -ErrorAction SilentlyContinue | Get-Content -Raw -Encoding utf8) -match 'cambia.txt \| Sustituido')
Teclas '{ESC}'
Comprobar 'Sincronizar en espejo' ((Test-Path "$a\s\destino\sub\nuevo.txt") -and (Get-Content "$a\s\destino\cambia.txt") -eq 'despues' -and -not (Test-Path "$a\s\destino\vieja"))
Teclas '^z'; Start-Sleep 3
Comprobar 'Deshacer la sincronizacion' ((Get-Content "$a\s\destino\cambia.txt") -eq 'antes, y mas largo' -and (Test-Path "$a\s\destino\vieja\sobra.txt") -and -not (Test-Path "$a\s\destino\sub"))
# El menu, con el teclado: la letra lleva a «Llevar a la papelera». Y la terminal.
New-Item -ItemType Directory "$a\menu" -Force | Out-Null; Set-Content "$a\menu\quita.txt" 'q'; Set-Content "$a\menu\zeta.txt" 'z'
Teclas '{F3}'; Teclas '^l'; Teclas "$a\menu{ENTER}"; Start-Sleep 1; Teclas '{HOME}'; Teclas '+{F10}'; Foto '9-menu'; Teclas 'a'; Teclas '{RIGHT}'; Foto '9-abrir-con'; Teclas '{ESC}'; Teclas 'l'; Teclas '{ENTER}'; Start-Sleep 2
Comprobar 'Menu con el teclado' (-not (Test-Path "$a\menu\quita.txt") -and (Test-Path "$a\menu\zeta.txt"))
# Elegir un sitio y buscar dentro.
$esc = [Environment]::GetFolderPath('Desktop'); New-Item -ItemType Directory "$esc\zz sitio de prueba" -Force | Out-Null
Teclas '^+f'; Teclas 'escritorio'; Foto '9-sitios'; Teclas '{ENTER}'; Teclas 'zz prueba'; Start-Sleep 1; Teclas '{ENTER}'; Start-Sleep 1; Teclas '^n'; Teclas 'aqui.txt{ENTER}'; Start-Sleep 1
Comprobar 'Buscar en un sitio elegido' (Test-Path "$esc\zz sitio de prueba\aqui.txt")
Copy-Item pruebas\muestras\pieza.stl "$esc\zz sitio de prueba"; Start-Sleep 1; Teclas '{HOME}'; Teclas '{DOWN}'; Teclas ' '; Start-Sleep 1; Foto '9-pieza'; Teclas ' '
# El texto de un PDF se puede elegir, sin Poppler.
New-Item -ItemType Directory "$a\texto" -Force | Out-Null; Copy-Item pruebas\muestras\hoja.pdf "$a\texto"; [System.Windows.Forms.Clipboard]::Clear()
Teclas '^l'; Teclas "$a\texto{ENTER}"; Start-Sleep 1; Teclas '{HOME}'; Teclas ' '; Start-Sleep 2; Teclas '^a'; Foto '9-texto'; Teclas '^c'; Start-Sleep 1
Comprobar 'Copiar el texto de un PDF' ([System.Windows.Forms.Clipboard]::GetText() -match 'Reunion del anio')
Teclas '{ESC}'; Teclas ' '
# Quitar un boton de la barra y volver a los de siempre.
Teclas '^k'; Teclas 'cambiar los botones'; Teclas '{ENTER}'; Teclas '{HOME}'; Teclas '{DELETE}'; Foto '9-barra'; Teclas '{ESC}'; Start-Sleep 2
Comprobar 'Cambiar la barra' ([bool](Select-String -Path "$dir\sesion.toml" -Pattern '^barra = ' -Quiet))
Teclas '^k'; Teclas 'cambiar los botones'; Teclas '{ENTER}'; Teclas '{F5}'; Teclas '{ESC}'; Start-Sleep 2
Comprobar 'La barra de siempre' (-not (Select-String -Path "$dir\sesion.toml" -Pattern '^barra = ' -Quiet))
# Un atajo cambiado desde los ajustes queda apuntado y sirve en el momento.
Teclas '^,'; Teclas '{END}'; Teclas '{UP 8}'; Teclas '{ENTER}'; Teclas 'ocultos'; Teclas '{ENTER}'; Teclas '^j'; Foto '9-atajos'
Comprobar 'Cambiar un atajo' ([bool](Select-String -Path "$dir\config.toml" -Pattern '^ocultos = "Ctrl\+J"' -Quiet))
Teclas '{F5}'; Comprobar 'Volver al de siempre' (-not (Select-String -Path "$dir\config.toml" -Pattern '^ocultos = ' -Quiet))
Teclas '{ESC}'; Teclas '{ESC}'; Teclas '{ESC}'
# Un script propio: se crea en su ventana, y se usa desde el menu y desde Ctrl+K.
New-Item -ItemType Directory "$a\mios" -Force | Out-Null; Set-Content "$a\mios\uno.txt" '1'; Set-Content "$a\mios\dos.jpg" '2'
Set-Content "$a\guion mio.ps1" 'Add-Content -LiteralPath salida.log -Value ($args -join "|")'
Teclas '^l'; Teclas "$a\mios{ENTER}"; Start-Sleep 1; Teclas '{HOME}'; Teclas '{DOWN}'
Teclas '^k'; Teclas 'tus scripts'; Teclas '{ENTER}'; Teclas '{INSERT}'; Teclas 'Zapatero'; Teclas '{TAB}'; Teclas "$a\guion mio.ps1"; Foto '9-script'; Teclas '{ENTER}'; Foto '9-scripts'; Teclas '{ESC}'
Teclas '+{F10}'; Teclas 'z'; Foto '9-menu-script'; Teclas '{ENTER}'; Start-Sleep 5
Comprobar 'Script desde el menu' ((Get-Content "$a\mios\salida.log" -ErrorAction SilentlyContinue) -like '*uno.txt')
Teclas '^k'; Teclas 'zapatero'; Teclas '{ENTER}'; Start-Sleep 5
Comprobar 'Script desde Ctrl+K' (@(Get-Content "$a\mios\salida.log" -ErrorAction SilentlyContinue).Count -eq 2)
# Las opciones de otros programas. La ultima son las propiedades, que abren su ventana en el proceso que pregunta.
Teclas '+{F10}'; Teclas 'm'; Teclas '{ENTER}'; Start-Sleep 6; Foto '9-menu-windows'; Contar -solo; Teclas '{END}'; Teclas '{ENTER}'; Start-Sleep 9; Foto '9-propiedades'
# Sin ninguna ventana suya, a los cuatro segundos se habria cerrado.
$prop = @(Get-Process docfiles | Where-Object { $_.Id -ne $p.Id })
Comprobar 'Opciones del Explorador' ($prop.Count -eq 1)
$prop | Stop-Process -Force -ErrorAction SilentlyContinue; [U]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1
# Expulsar un disco: uno de mentira, que Windows trata como los demas.
$vhd = "$env:TEMP\prueba-$modo.vhd"
"create vdisk file=`"$vhd`" maximum=64 type=expandable`nselect vdisk file=`"$vhd`"`nattach vdisk`ncreate partition primary`nformat fs=ntfs quick label=QUITAME`nassign letter=Q" | Set-Content "$env:TEMP\disco.txt"
diskpart /s "$env:TEMP\disco.txt" | Select-Object -Last 3; Start-Sleep 6
Comprobar 'Disco de prueba puesto' (Test-Path Q:\)
Teclas '^l'; Teclas 'Q:\{ENTER}'; Start-Sleep 1; Teclas '^k'; Teclas 'expulsar'; Foto '9-expulsar'; Teclas '{ENTER}'; Start-Sleep 8; Foto '9-expulsado'
Comprobar 'Expulsar un disco' (-not (Test-Path Q:\))
# Las propiedades: quitar la ubicacion de una foto, y deshacerlo.
$f2 = New-Item -ItemType Directory -Force "C:\datos-$modo\propias"; Copy-Item pruebas\muestras\con-sitio.jpg $f2
function Sitio { $i = [System.Drawing.Image]::FromFile("$f2\con-sitio.jpg"); $r = $i.PropertyIdList; $i.Dispose(); $r -contains 2 }
Teclas '^l'; Teclas "$f2{ENTER}"; Start-Sleep 2; Teclas '{HOME}'; Teclas '%{ENTER}'; Start-Sleep 2; Foto '9-propias-1'; Contar -solo
Teclas '^{PGDN}'; Start-Sleep 1; Foto '9-propias-2'; Contar -solo
Teclas '^{PGDN}'; Start-Sleep 1; Foto '9-propias-3'
$z = New-Object U+Q; [U]::GetClientRect($h, [ref]$z) | Out-Null; $izq = [int](($z.W - [math]::Min($z.W - 24, 640)) / 2); $arr = [int](($z.H - [math]::Min($z.H - 24, 620)) / 2)
$habia = Sitio; [U]::Click((X ($izq + 26)), (Y ($arr + 348))); Contar -solo
Teclas '^{ENTER}'; Start-Sleep 3
Comprobar 'Quitar la ubicacion de una foto' ($habia -and -not (Sitio))
Teclas '^z'; Start-Sleep 3; Comprobar 'Deshacerlo' (Sitio)
Teclas '{HOME}'; Teclas '%{ENTER}'; Start-Sleep 1; Teclas '^a'; Teclas 'con otro nombre.jpg'; Teclas '^{ENTER}'; Start-Sleep 2
Comprobar 'Cambiar el nombre en las propiedades' (Test-Path "$f2\con otro nombre.jpg")
# La ayuda: se abre, se busca, se elige todo el texto de una linea y se copia.
[System.Windows.Forms.Clipboard]::Clear(); Teclas '{F1}'; Teclas 'bandeja'; Foto '9-ayuda'; Contar -solo
$z = New-Object U+Q; [U]::GetClientRect($h, [ref]$z) | Out-Null; $lado = [int][math]::Min(($z.W - 32) * 0.34, 270)
[U]::Drag((X (16 + $lado + 30)), (Y 80), (X (16 + $lado + 180)), (Y 82)); [U]::Up(); Teclas '^c'
Comprobar "Ayuda con F1 ($([System.Windows.Forms.Clipboard]::GetText()))" ([System.Windows.Forms.Clipboard]::GetText() -like '*bandeja*')
Teclas '{ESC}'; Teclas '{ESC}'
# Una sola ventana: lo que se abre despues va a una pestana de la que ya hay.
$a2 = New-Item -ItemType Directory -Force "C:\datos-$modo\otra carpeta"; Set-Content "$a2\grande.bin" ('x' * 3000000); Set-Content "$a2\chico.txt" 'c'
$otro = Start-Process "$dir\docfiles.exe" "`"$a2`"" -PassThru
Comprobar 'El segundo se cierra solo' ($otro.WaitForExit(8000)); Start-Sleep 2; Foto '9-una-ventana'
Comprobar 'Una sola ventana' (@(Get-Process docfiles).Count -eq 1)
Teclas '^+c'; Comprobar 'En una pestana suya' ((Get-Clipboard) -like '*otra carpeta*')
# Filtrar por datos: solo el de tres megas.
Teclas '^f'; Teclas '>1mb'; Start-Sleep 1; Foto '9-filtro'; Teclas '^c'
Comprobar 'Filtrar por tamano' ("$([System.Windows.Forms.Clipboard]::GetFileDropList())" -like '*grande.bin')
Teclas '{ESC}'; Teclas '{ESC}'
# Ventana nueva: un proceso mas, que no toca la sesion.
Teclas '^k'; Teclas 'ventana nueva'; Teclas '{ENTER}'; Start-Sleep 4; Foto '9-ventana-nueva'
$dos = @(Get-Process docfiles | Where-Object { $_.Id -ne $p.Id })
Comprobar 'Ventana nueva' ($dos.Count -eq 1)
$dos | ForEach-Object { $_.CloseMainWindow() | Out-Null }; Start-Sleep 2
# El buscador en los cuadros de otros programas. Cada cuadro escribe lo que devuelve.
Teclas '^l'; Teclas "$a2{ENTER}"; Start-Sleep 2
@'
param($tipo, $sale)
Add-Type -AssemblyName System.Windows.Forms
if ($tipo -eq 'carpeta') { $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = 'PRUEBA'; $d.UseDescriptionForTitle = $true; $d.InitialDirectory = 'C:\Windows' }
else {
  $d = if ($tipo -like 'abrir*') { New-Object System.Windows.Forms.OpenFileDialog } else { New-Object System.Windows.Forms.SaveFileDialog }
  $d.Title = 'PRUEBA'; $d.InitialDirectory = 'C:\Windows'; $d.AutoUpgradeEnabled = $tipo -notlike '*antiguo'
  if ($tipo -like 'guardar*') { $d.FileName = 'informe.txt'; $d.Filter = 'Texto|*.txt' }
}
$r = $d.ShowDialog()
"$r $($d.FileName)$($d.SelectedPath)" | Set-Content $sale -Encoding utf8
'@ | Set-Content "$env:TEMP\cuadro.ps1" -Encoding utf8
function Pulsa($t) { [System.Windows.Forms.SendKeys]::SendWait($t); Start-Sleep -Milliseconds 1500 }
function Cuadro($tipo, $busca, $luego) {
  $sale = "$out\cuadro-$tipo.txt"; Remove-Item $sale -ErrorAction SilentlyContinue
  $c = Start-Process pwsh "-NoProfile -STA -WindowStyle Hidden -File `"$env:TEMP\cuadro.ps1`" $tipo `"$sale`"" -PassThru
  $q = [IntPtr]::Zero
  for ($i = 0; $i -lt 40 -and $q -eq [IntPtr]::Zero; $i++) { Start-Sleep -Milliseconds 500; $q = [U]::FindWindow('#32770', 'PRUEBA') }
  Start-Sleep 2; [U]::SetForegroundWindow($q) | Out-Null; Start-Sleep 2
  Pulsa '^g'; if ($busca) { Pulsa $busca }
  Foto "9-cuadro-$tipo"; if ($tipo -in 'guardar', 'carpeta') { Contar -solo }
  Pulsa '{ENTER}'; Start-Sleep 2; Foto "9-cuadro-$tipo-despues"
  if ($tipo -eq 'guardar') { Contar -solo }
  Pulsa $luego; Start-Sleep 2
  $r = "$(Get-Content $sale -Encoding utf8 -ErrorAction SilentlyContinue)"
  if (-not $r) { Contar -solo; $c | Stop-Process -Force }
  $r
}
$dada = $null
foreach ($x in @(
  @('guardar', '', '{ENTER}', "OK $a2\informe.txt"),
  @('guardar-antiguo', '', '{ENTER}', "OK $a2\informe.txt"),
  @('abrir', "datos-$modo b", 'chico.txt{ENTER}', "OK $b\chico.txt"),
  @('carpeta', '', '{ENTER}', "OK $a2"))) {
  if ($x[0] -eq 'abrir') { Set-Content "$b\chico.txt" 'b' }
  $dada = @(Cuadro $x[0] $x[1] $x[2]); $dada | Select-Object -SkipLast 1; "  $($x[0]): $($dada[-1])"
  Comprobar "Ctrl+G en el cuadro de $($x[0])" ($dada[-1] -eq $x[3])
}
# Con programas de verdad: el Bloc de notas y Edge.
$nota = Start-Process notepad -PassThru; Start-Sleep 5; Pulsa 'hola'; Pulsa '^s'; Start-Sleep 3
Pulsa '^g'; Foto '9-bloc'; Pulsa '{ENTER}'; Start-Sleep 2; Pulsa 'del-bloc.txt'; Pulsa '{ENTER}'; Start-Sleep 2; Foto '9-bloc-despues'
Comprobar 'Ctrl+G en el Bloc de notas' (Test-Path "$a2\del-bloc.txt")
if (-not (Test-Path "$a2\del-bloc.txt")) { Contar -solo }
Get-Process notepad -ErrorAction SilentlyContinue | Stop-Process -Force
Set-Content "$a2\pagina.html" '<title>LLEGADO</title>hola'
Start-Process msedge "--no-first-run --no-default-browser-check --user-data-dir=$env:TEMP\edge-$modo about:blank"; Start-Sleep 9
Pulsa '^o'; Start-Sleep 4; Pulsa '^g'; Foto '9-edge'; Contar -solo; Pulsa '{ENTER}'; Start-Sleep 2; Pulsa 'pagina.html{ENTER}'; Start-Sleep 4; Foto '9-edge-despues'
$titulo = "$((Get-Process msedge -ErrorAction SilentlyContinue).MainWindowTitle)"
Comprobar "Ctrl+G en Edge ($($titulo.Trim()))" ($titulo -like '*LLEGADO*')
Get-Process msedge -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep 2
$antes = @(Get-Process powershell, pwsh, WindowsTerminal, OpenConsole -ErrorAction SilentlyContinue).Id
Teclas '^+t'; Start-Sleep 4; Foto '9-terminal'
$nuevas = @(Get-Process powershell, pwsh, WindowsTerminal, OpenConsole -ErrorAction SilentlyContinue | Where-Object { $_.Id -notin $antes })
Comprobar "Abrir terminal ($($nuevas.Name -join ', '))" ($nuevas.Count -gt 0)
$nuevas | Stop-Process -Force -ErrorAction SilentlyContinue; Start-Sleep 1
Foto '6-final'
# El registro del programa, para saber que paso si algo falla.
[U]::SetForegroundWindow($h) | Out-Null
[System.Windows.Forms.SendKeys]::SendWait('{F12}'); Start-Sleep 1; Foto '7-medidas'
$r = New-Object U+Q; [U]::GetClientRect($h, [ref]$r) | Out-Null
[U]::Click((X ($r.W - 130)), (Y ($r.H - 26 - 200 + 104)))
Start-Sleep 1
if (Test-Path "$dir\informe.txt") { Get-Content "$dir\informe.txt" -Encoding utf8 } else { 'Sin informe' }
Comprobar 'Sigue abierto' (-not $p.HasExited)
$p.Refresh(); "Memoria privada: $([int]($p.PrivateMemorySize64 / 1MB)) MB"
Start-Sleep 4; $p.Refresh(); $antes = $p.TotalProcessorTime.TotalMilliseconds; Start-Sleep 6; $p.Refresh(); $gasto = $p.TotalProcessorTime.TotalMilliseconds - $antes
Comprobar "Quieto no gasta procesador ($([int]$gasto) ms en 6 s)" ($gasto -lt 200)
# Una carpeta con muchos archivos a la que no paran de llegar cambios.
$mucho = New-Item -ItemType Directory -Force "C:\datos-$modo\mucho"; 1..20000 | ForEach-Object { [IO.File]::WriteAllText("$mucho\archivo $_.txt", '') }
[U]::SetForegroundWindow($h) | Out-Null; Teclas '^l'; Teclas "$mucho{ENTER}"; Start-Sleep 4; $p.Refresh(); $antes = $p.TotalProcessorTime.TotalMilliseconds
1..60 | ForEach-Object { [IO.File]::AppendAllText("$mucho\bajando.part", 'x'); Start-Sleep -Milliseconds 100 }
$p.Refresh(); $gasto = $p.TotalProcessorTime.TotalMilliseconds - $antes; "Con cambios seguidos en 20000 archivos: $([int]$gasto) ms de procesador en 6 s"
# El progreso en el icono de la barra de tareas, con la ventana minimizada: verde mientras copia, y amarillo si queda algo por decidir.
function Barra {
  $s = [System.Windows.Forms.Screen]::PrimaryScreen; $alto = $s.Bounds.Height - $s.WorkingArea.Height
  $i = New-Object System.Drawing.Bitmap $s.Bounds.Width, $alto; [System.Drawing.Graphics]::FromImage($i).CopyFromScreen(0, $s.WorkingArea.Height, 0, 0, $i.Size)
  $v = 0; $m = 0
  for ($y = 0; $y -lt $alto; $y++) { for ($x = 200; $x -lt $i.Width - 230; $x++) { $c = $i.GetPixel($x, $y); if ($c.G -gt $c.R + 50 -and $c.G -gt $c.B + 50) { $v++ } elseif ($c.R -gt 150 -and $c.G -gt 90 -and $c.G -lt $c.R -and $c.B -lt $c.G - 60) { $m++ } } }
  [pscustomobject]@{ Verde = $v; Amarillo = $m }
}
$gr = New-Item -ItemType Directory -Force "C:\datos-$modo\grande"; $gd = New-Item -ItemType Directory -Force "C:\datos-$modo\grande-aqui"
$trozo = New-Object byte[] (64MB); (New-Object Random 1).NextBytes($trozo)
1..3 | ForEach-Object { $w = [IO.File]::Create("$gr\grande $_.bin"); 1..24 | ForEach-Object { $w.Write($trozo, 0, $trozo.Length) }; $w.Close() }
Teclas '^l'; Teclas "$gr{ENTER}"; Start-Sleep 1; Teclas '^a'; Teclas '^c'; Teclas '^l'; Teclas "$gd{ENTER}"; Start-Sleep 1
$cero = Barra; [U]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep -Milliseconds 700; [U]::ShowWindow($h, 6) | Out-Null
$verde = 0; $reloj = [Diagnostics.Stopwatch]::StartNew(); $n = 0
while ($reloj.Elapsed.TotalSeconds -lt 90) {
  $c = Barra; if ($c.Verde -gt $verde) { $verde = $c.Verde; if ($n -lt 6) { $n++; Foto "9-icono-$n" } }
  if ((Get-ChildItem $gd -Filter 'grande ?.bin').Count -eq 3) { break }; Start-Sleep -Milliseconds 300
}
Start-Sleep 2; $c = Barra; Foto '9-icono-fin'; "Icono: verde $($cero.Verde) -> $verde -> $($c.Verde), amarillo $($cero.Amarillo) -> $($c.Amarillo), en $([int]$reloj.Elapsed.TotalSeconds) s"
Comprobar 'El icono enseña el progreso' ($verde -gt $cero.Verde + 8)
Comprobar 'Y lo quita al acabar' ($c.Verde -le $cero.Verde + 4)
# Un solo archivo nuevo tarda lo justo para minimizar, y los tres repetidos se quedan por decidir.
[U]::ShowWindow($h, 9) | Out-Null; Start-Sleep 1; Remove-Item "$gd\grande 1.bin"; Start-Sleep 1; $cero = Barra
[U]::SetForegroundWindow($h) | Out-Null; Start-Sleep -Milliseconds 300; [System.Windows.Forms.SendKeys]::SendWait('^v'); Start-Sleep -Milliseconds 300; [U]::ShowWindow($h, 6) | Out-Null
$reloj.Restart(); while ($reloj.Elapsed.TotalSeconds -lt 60 -and -not (Test-Path "$gd\grande 1.bin")) { Start-Sleep -Milliseconds 300 }; Start-Sleep 3
$c = Barra; Foto '9-icono-pregunta'; "Icono: amarillo $($cero.Amarillo) -> $($c.Amarillo), en $([int]$reloj.Elapsed.TotalSeconds) s"
Comprobar 'El icono avisa de que hay algo por decidir' ($c.Amarillo -gt $cero.Amarillo + 8)
[U]::ShowWindow($h, 9) | Out-Null; [U]::SetForegroundWindow($h) | Out-Null; Start-Sleep 2; $c = Barra; Foto '9-icono-vuelta'
Comprobar 'Y se quita al volver' ($c.Amarillo -le $cero.Amarillo + 4)
Teclas '{ESC}'; Teclas '{ESC}'; Remove-Item $gr, $gd -Recurse -Force
$p.CloseMainWindow() | Out-Null
Comprobar 'Se cierra bien' ($p.WaitForExit(5000) -and $p.ExitCode -eq 0)
Comprobar 'Guarda la sesion a su lado' (Test-Path "$dir\sesion.toml")
Get-Content "$dir\sesion.toml" -Encoding utf8 | Select-String 'menu_visto'
$ex.Quit()
# Se pierde la tarjeta grafica (en un equipo de verdad, al actualizar su controlador): tiene que seguir, con todas sus imagenes.
$env:DOCFILES_PERDER = '1'; $q = Start-Process "$dir\docfiles.exe" "$pwd\pruebas\muestras" -PassThru; Start-Sleep 4; $q.Refresh(); $h = $q.MainWindowHandle
Teclas '^1'; Start-Sleep 4; [U]::Click(400, 300); Teclas '{HOME}'; Teclas '{RIGHT}'; Start-Sleep 3; Contar -solo
Comprobar 'Sigue tras perder la tarjeta' (-not $q.HasExited); $env:DOCFILES_PERDER = $null
$q.CloseMainWindow() | Out-Null; $q.WaitForExit(5000) | Out-Null; if (-not $q.HasExited) { $q.Kill() }
$texto = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes("$pwd\target\release\docfiles.exe"))
Comprobar 'No necesita Visual C++' ($texto -notmatch '(?i)vcruntime140|msvcp140')
"Tamano: $([math]::Round((Get-Item target\release\docfiles.exe).Length / 1MB, 2)) MB"
if ($fallos) { throw "Han fallado: $($fallos -join ', ')" }
