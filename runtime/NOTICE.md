# Motor de video de ur-wallpaper

ur-wallpaper carga dinámicamente **libmpv**; su código Rust conserva la licencia MIT.
La DLL de Windows se distribuye bajo LGPL: consulta `LICENSE.LGPL` y conserva
este aviso, la licencia y `build-details.md` al copiar la carpeta `runtime`.
Puedes reemplazar la DLL por una compilación compatible con la API C 2 de libmpv.

Distribución original (compilación **LGPL x86_64**, sin modificaciones):
https://github.com/mpv-player/mpv/releases/tag/git-release

Paquete utilizado:
`libmpv-v0.42.0-dev-gaf46702b0-49878820951-x86_64-w64-mingw32-lgpl.zip`

SHA-256 del ZIP:
`a2718f3cda5ccfc8e1d3a1ce125d57747eed54e775401678c16a0a4860651b43`

Código fuente correspondiente y recetas de construcción:

- mpv: https://github.com/mpv-player/mpv/tree/af46702b0501c33c3affee36bd0b2ea871528b83
- Compilación Windows: https://github.com/mpv-player/mpv/blob/af46702b0501c33c3affee36bd0b2ea871528b83/.github/workflows/build.yml
- FFmpeg: https://github.com/FFmpeg/FFmpeg/tree/bb656ea1c5eda6ad094645d9532b8623ac74c3a1
- Entorno y dependencias: consulta los commits, versiones, sumas y la imagen
  `ghcr.io/ffmpeg-builds/ffmpeg-builds/win64-lgpl` indicados en `build-details.md`.

Documentación de la API: https://mpv.io/manual/stable/

No se modifica el registro de códecs ni el PATH de Windows. La aplicación no
descarga componentes ni consulta servicios en línea al reproducir tus archivos.
