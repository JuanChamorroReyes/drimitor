# Drimitor

Monitor de CPU, GPU NVIDIA, RAM, consumo, FPS, disco y red para Windows 11, con overlay opcional para juegos.

<img src="assets/logo.png" width="128" alt="Logo de Drimitor">

## Instalar

1. Descarga `Drimitor-Setup-x.y.z.exe` desde [Releases](../../releases/latest).
2. Ábrelo y pulsa **Continuar** y luego **Instalar**.
3. Cuando Windows pida permiso, elige **Sí**. ¡Listo!

Si aparece "Windows protegió su PC", pulsa **Más información** y luego **Ejecutar de todas formas**.
Sale porque el instalador no tiene una firma digital de pago.

**Actualizar:** Drimitor te avisa cuando hay una versión nueva. Pulsa **Actualizar** o déjalo para más tarde.

**Desinstalar:** Configuración > Aplicaciones > Drimitor.

Drimitor busca versiones al abrirse y cada 6 horas. Solo acepta descargas de las Releases de este
repositorio cuyo SHA-256 coincide con el que publica GitHub.

## Uso

- **Ctrl+Shift+F10** activa o desactiva el overlay. El programa debe seguir abierto o en segundo plano.
- En la pestaña **Overlay** arrastras el overlay al lugar de la pantalla que quieras y ordenas sus datos,
  también arrastrando. **Ver en mi pantalla** lo muestra unos segundos sin abrir un juego.
- Al cerrar con la **X**, Drimitor sigue en los iconos ocultos, junto al reloj. Para cerrarlo del todo, haz clic
  derecho en su icono y elige **Salir**. Se puede cambiar en **Ajustes**.
- El overlay también muestra la **hora** y cuánto llevas en el juego.
- En **Overlay > Tu animación** puedes añadir un GIF, PNG animado o WebP con fondo transparente. Se mueve más rápido
  cuanto más exigido está el PC, y tiembla cuando está casi a tope.
- El botón del **sol** o la **luna**, arriba a la derecha, cambia entre modo claro y oscuro.
- `drimitor.exe --dump | more` imprime una lectura de todos los sensores.
- La configuración se guarda en `%APPDATA%\Drimitor\config.json`.

## Qué requiere administrador

| Dato | Requisitos |
|---|---|
| Temperatura de CPU (Intel) y RAM (DDR5, chipset Intel) | Administrador y [PawnIO](https://pawnio.eu/) (`winget install namazso.PawnIO`) |
| FPS | Administrador |
| Todo lo demás | Nada |

El programa solo lee sensores: no escribe registros de la CPU ni datos en los módulos de RAM.
Los FPS salen de los eventos ETW de Windows, sin tocar el proceso del juego.

## Limitaciones

- No mide el consumo de la RAM: la CPU probada informa 0 W y leer el regulador del módulo
  exigiría escribir en él.
- El overlay no inyecta código en los juegos, por lo que no se ve sobre pantalla completa
  *exclusiva*; en ese caso usa "ventana sin bordes".
- Solo lee la primera GPU NVIDIA.

## Publicar una versión

1. Cambia `version` en `Cargo.toml`, escribe las novedades en `NOVEDADES.md`, compila (actualiza `Cargo.lock`) y haz commit.
2. `git tag v1.1.0` y `git push origin main v1.1.0`.

GitHub Actions compila y, cuando lo apruebas, publica la Release. El repositorio debe ser público: si es privado, los
programas instalados no pueden ver las versiones nuevas.

## Compilar

`.\build.ps1` deja el instalador en `dist` (o `.\build.ps1 test`). Requiere Rust (`stable-x86_64-pc-windows-gnu`) y `as.exe` y
`dlltool.exe` de [w64devkit](https://github.com/skeeto/w64devkit) en `%USERPROFILE%\w64devkit\as-only`,
y el resto de w64devkit en `%USERPROFILE%\w64devkit` para incrustar el icono.

`assets/IntelMSR.bin` y `assets/SmbusI801.bin` son módulos de
[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) 0.2.12, sin modificar, con licencia
LGPL-2.1 (`assets/PawnIO-modules-LICENSE.txt`).

La letra es [Geist](https://github.com/vercel/geist-font) 1.10.0, con licencia SIL OFL 1.1
(`assets/Geist-OFL.txt`). `tools/geist-tabular.pl` le activa las cifras de ancho fijo.

## Licencia

[MIT](LICENSE). Los módulos de PawnIO incluidos en `assets` conservan la suya (LGPL-2.1), igual que la
fuente Geist (OFL-1.1).
