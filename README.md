# ur-wallpaper

Aplicación de escritorio en **Rust para Windows 10/11** que pone imágenes, GIF y videos
locales detrás de los iconos del escritorio. Sin cuentas, servidores, catálogo
remoto ni telemetría. Los archivos permanecen donde los guardaste.

## Usar la aplicación

1. Abre `ur-wallpaper.exe`.
2. Usa **Importar → Carpeta existente…** para vincular una carpeta real o arrástrala a la ventana.
3. Abre un álbum, selecciona un fondo y elige la pantalla y el encuadre.
4. Pulsa **Usar como fondo**. Los cambios de ajustes también se confirman con ese botón.
5. Cierra la ventana cuando quieras: ur-wallpaper continúa en la bandeja y conserva el fondo.
   El icono de ur-wallpaper permite abrir la galería, pausar, reanudar o quitar el fondo.
   **Salir de ur-wallpaper** termina el proceso y deja visible tu fondo anterior de Windows.

La galería tiene tema oscuro, álbumes con portadas, miniaturas grandes, búsqueda
en la vista actual y filtros de imágenes, GIF o videos. **Mi galería**, **Álbumes** y
**Sin álbum** organizan la colección; un clic abre el álbum o los controles de un
fondo. Solo muestra subcarpetas y archivos compatibles; no recorre el disco completo.

**Sin álbum** conserva los archivos importados en versiones anteriores.
Ahí **Importar → Imágenes, GIF y videos…** añade referencias a los originales. Dentro
de un álbum, copia el archivo elegido a esa carpeta y conserva el original.
También puedes arrastrar varios archivos para importarlos.

**+ Álbum** crea una carpeta real. En la galería principal se guarda dentro de
`%LOCALAPPDATA%\LumaWallpaper\Álbumes`; dentro de otro álbum crea una subcarpeta.
El menú contextual permite
**Renombrar** o **Mover a…** dentro de las carpetas vinculadas. Estas acciones
modifican los archivos reales, actualizan las referencias guardadas y no
sobrescriben destinos existentes. No se modifica una raíz vinculada ni se
siguen enlaces a otras carpetas. Desvincular una carpeta o quitar una referencia
no borra archivos. Si los mueves fuera de ur-wallpaper, actualiza la carpeta con **F5**.
Al salir de ur-wallpaper, las copias o movimientos ya iniciados terminan antes de salir
y se guardan sus referencias actualizadas.
Puedes usar **Ctrl+F** para buscar, **F2** para renombrar y doble clic para
aplicar un fondo.

En **Pantallas y encuadre** elige **Una pantalla**, **Todas las pantallas** o
**Elegir varias**. Se repite el fondo en cada pantalla elegida; solo se sustituyen
esas asignaciones. Para fondos independientes, aplica un archivo a la pantalla 1
y otro a la 2, 3, etc. Cada pantalla tiene sus propios botones **Pausar** y
**Quitar fondo**. El menú de la bandeja controla todas a la vez.

En **Preferencias → Iniciar con Windows** puedes activar o desactivar el arranque
automático para tu usuario. ur-wallpaper restaura las asignaciones aplicadas correctamente
con su pantalla, encuadre y límites, sin abrir la galería. Se guardan los nombres
de dispositivo de Windows; las pantallas desconectadas conservan su asignación
sin trasladarla a otra. Examinar o previsualizar otro archivo no cambia los fondos
guardados. Quitar un fondo también elimina su restauración. Reabrir el ejecutable muestra la misma
instancia; no crea otro motor.

El registro usa el valor `ur-wallpaper` de
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, con la ruta entre comillas
y los argumentos `--background --resume`. Al iniciar con esta opción activada,
se actualiza la ruta del ejecutable y se retira el registro antiguo `LumaWallpaper`.
No necesita servicio ni administrador.

Argumentos opcionales: `--resume` restaura los fondos guardados; `--background` inicia
en la bandeja; `--quit` pide salir a la instancia actual. Al migrar desde una
versión sin historial de aplicación, `--resume` usa la selección guardada.

**Formatos:** PNG, JPEG, BMP y WebP estático; GIF animado; MP4 y WebM locales en bucle
y sin audio. Los videos requieren la carpeta `runtime` junto al ejecutable.
La transparencia
se compone sobre azul oscuro. APNG y WebP animado se presentan como imagen estática.
Esta versión no reproduce HTML ni proyectos de Steam Wallpaper Engine.

## Consumo de recursos

- Las imágenes estáticas no tienen un bucle de dibujo continuo.
- Los GIF usan sus duraciones originales; el límite de 1–60 FPS limita los
  redibujados y puede saltar fotogramas, sin ralentizar la duración del GIF.
- El botón **Modo tranquilo · 12 FPS** limita los GIF.
- Los videos usan libmpv dentro del mismo proceso, con Direct3D 11 y decodificación
  por hardware automática. Si el códec o la GPU no la permiten, se usa CPU con
  hasta dos hilos de decodificación. Los controles indican el decodificador usado.
  Los fotogramas no se copian a buffers de Rust ni pasan por GDI.
- Los videos se leen progresivamente, sin precargar el archivo completo, con
  presupuestos de cola del demultiplexor de 8 MiB y 1 MiB de retroceso. Estos valores
  no representan el consumo total del decodificador ni la memoria de GPU.
- Sin audio, subtítulos, scripts, interpolación ni efectos de posprocesado. Los
  videos conservan sus FPS originales; el control de FPS es exclusivo de los GIF.
  Para menor consumo convienen videos de 1080p a 24–30 FPS. Un reproductor por
  pantalla permite pausar cada una por separado; varios videos aumentan el consumo.
- La interfaz no tiene un temporizador de refresco continuo: se actualiza con
  la interacción, los resultados de cargas y los cambios de estado del motor.
- La galería solo lee la carpeta abierta, en segundo plano. La cuadrícula está
  virtualizada y solicita miniaturas solo para sus filas visibles. Un trabajador
  usa una cola de 24 solicitudes y una caché LRU de 64 texturas de hasta 256 × 192
  píxeles (hasta 12 MB de píxeles). Las portadas de GIF leen solo el primer fotograma.
  Las portadas de álbum examinan como máximo 256 entradas, sin descender a subcarpetas.
  Se actualiza manualmente con F5 o Actualizar.
- Las tarjetas de video muestran un icono de reproducción; explorar una carpeta
  no inicia decodificadores de video para crear miniaturas o vistas previas animadas.
- Al ocultar la galería se liberan sus miniaturas y su vista previa. El fondo
  conserva sus propios datos. Las notificaciones nativas despiertan la interfaz
  oculta solo cuando hay trabajo, sin un temporizador de refresco.
- Al minimizar también se detienen la vista previa animada y las solicitudes de miniaturas;
  los fondos del escritorio siguen con su reproducción independiente.
- La vista previa usa como máximo 480 × 300 píxeles, calculados sin crear otra
  copia RGBA de la imagen completa. La carga inicial ocurre fuera del hilo UI.
- Pausa configurable por batería y aplicaciones que cubren cada pantalla.
- Pausa por bloqueo de sesión y notificación de pantalla apagada de Windows.
- Vista previa animada opcional, limitada a 12 FPS; está detenida inicialmente.
- Los GIF se precargan fuera del hilo de interfaz y se limitan a 1280 × 720,
  128 MB de píxeles y 1500 fotogramas. Los que exceden el presupuesto se rechazan
  completos, sin reproducir solo una parte. Las imágenes se limitan a 3840 × 2160.
- Imágenes/GIF de hasta 256 MB y dimensiones de entrada de hasta 8192 × 8192.
  El conjunto de imágenes/GIF activos tiene un presupuesto de 256 MB de píxeles;
  el mismo recurso aplicado a varias pantallas comparte los datos decodificados.
  Los videos no tienen ese límite de archivo porque se leen progresivamente.

El presupuesto de 128 MB corresponde a los píxeles de un GIF decodificado, no a
la RAM total del proceso. Seleccionar otro archivo mientras hay un fondo activo
puede mantener ambos en memoria. El tamaño, FPS, resolución y composición de
Windows afectan el consumo. Todavía no hay una comparativa de rendimiento contra
Wallpaper Engine.

## Compilar

Necesitas Rust estable y el toolchain `x86_64-pc-windows-gnu`. El archivo
`rust-toolchain.toml` fija esa variante y el componente `llvm-tools`. El script
prepara el enlazador y el generador de bibliotecas de importación incluidos en
Rust, evitando depender de Visual Studio C++ o de una instalación de MinGW.

```powershell
.\scripts\setup-video.ps1
.\scripts\cargo.ps1 run
.\scripts\cargo.ps1 test --locked
.\scripts\cargo.ps1 -CargoArguments @('clippy', '--locked', '--all-targets', '--', '-D', 'warnings')
.\scripts\cargo.ps1 build --release --locked
.\scripts\setup-video.ps1 -Package
```

El script admite tanto Rust instalado en el equipo como una instalación local
en `.tools` dentro del proyecto. Sus cambios de entorno se restauran al terminar.
Usa el script para que LLD y las herramientas de importación estén disponibles;
no modifica el PATH del sistema. Se usa LLD para evitar incompatibilidades entre
las bibliotecas de importación de Windows y el enlazador GNU.

El ejecutable se genera en `target/release/ur-wallpaper.exe`. La primera
compilación descarga las dependencias; la aplicación no necesita Internet.
Para distribuirlo, copia también `target/release/runtime`. La DLL de libmpv se
descarga de la compilación LGPL x86_64 oficial y se comprueba con SHA-256.
No se instala ningún códec ni se modifica el PATH. El motor se carga solo al
reproducir un video. Licencia y fuentes correspondientes en `runtime/NOTICE.md`.

## Organización

El logo original se conserva en `assets/logo.png`. `scripts/make-icons.ps1`
genera `assets/app.ico` (16–256 px) y `assets/icon-64.png`, manteniendo su proporción.
Estos archivos se versionan e incrustan al compilar; la aplicación no necesita
archivos de icono externos para ejecutarse.

- `src/app.rs`: ventana nativa con egui/eframe y carga de archivos en segundo plano.
- `src/media.rs`: decodificación, presupuesto de memoria y temporización del GIF.
- `src/model.rs`: configuración, política de pausa y encuadre.
- `src/library.rs`: exploración local, filtros, nombres y operaciones sin reemplazo.
- `src/platform.rs`: selector de archivos de Windows y enumeración de monitores.
- `src/engine.rs`: hilo Win32, notificaciones de energía/sesión y dibujo GDI.
- `src/engine_loop.rs`: asignaciones, reproducción y políticas por monitor.
- `src/video.rs`: carga dinámica de libmpv y salida GPU nativa.
- `src/tray.rs`: bandeja nativa, instancia única y visibilidad de la galería.
- `src/startup.rs`: registro de inicio de sesión para el usuario actual.
- `src/thumbnails.rs`: portadas bajo demanda y caché limitada.
- `tests/local_media.rs`: pruebas con PNG y GIF reales generados durante el test.
- `tests/library.rs`: navegación, límites de carpetas, importación, movimientos,
  protección de archivos, migración de ajustes y tamaño de las vistas previas.

Los ajustes se guardan en `%LOCALAPPDATA%/LumaWallpaper/settings.json`.
Se conserva este nombre interno por compatibilidad con los ajustes y álbumes
existentes; el cambio a ur-wallpaper no mueve ni borra tus fondos.
La interfaz usa OpenGL; las imágenes/GIF usan buffers BGRX y GDI, y los videos
usan libmpv con Direct3D 11 en el mismo proceso. No hay navegador ni reproductor
externo. Los escaneos y operaciones de archivos se ejecutan bajo
demanda; no hay indexador, servidor, watcher recursivo ni servicio en la nube.

## Compatibilidad del escritorio

La integración con las capas de Explorer no es una API pública de Microsoft.
ur-wallpaper detecta el escritorio clásico (hijo de `WorkerW`) y la composición de Windows
11 24H2 o posterior (hijo de `Progman`, con `WS_EX_LAYERED`, debajo de los iconos
y encima del fondo de Windows). El ejecutable incorpora el manifiesto de Windows
necesario para componer ventanas hijas y manejar monitores con distintas escalas.
Si no se encuentra un contenedor compatible, ur-wallpaper muestra un error.
Tras reiniciar Explorer, desconectar la pantalla o cambiar su resolución, puede
ser necesario actualizar las pantallas y volver a aplicar el fondo.

La numeración depende del orden que entrega Windows; la pantalla principal se
identifica con **Principal** en el selector. El tamaño de la imagen no necesita
coincidir con el del monitor: el encuadre calcula la escala o el recorte.

Para diagnosticar la colocación de un fondo ya aplicado en Windows 11 24H2+:

```powershell
.\scripts\cargo.ps1 -CargoArguments @('run', '--example', 'desktop_probe', '--', '--assert-layered')
```

Esta comprobación lee la jerarquía, los estilos y el orden de las ventanas;
no sustituye verificar visualmente que la imagen se ve en el monitor elegido.

## Próximas ampliaciones

Fondos panorámicos extendidos entre pantallas y escenas interactivas locales.

Código de ur-wallpaper: MIT. Motor opcional de video: LGPL (consulta `runtime/NOTICE.md`).
