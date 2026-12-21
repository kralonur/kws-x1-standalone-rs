# KWS-X1 Large

Versión experimental para el KOWSI KWS-X1, basada en el proyecto de [kralonur](https://github.com/kralonur/kws-x1-standalone-rs) con los cambios del fork de Chrislna. No se ha probado en hardware. Conserva una versión que ya te funcione y su flasher.

## Versiones

La versión predeterminada es Lite. Mantiene las gráficas de tres horas, ENERGY MEMORY,
PD Sniff en directo y la instalación por USB. Omite las sesiones de carga, las
capturas de pantalla y la unidad USB CHARGE LOG. Las combinaciones de botones
para grabar o capturar quedan inactivas. Los sectores de datos siguen reservados.

Para compilar Lite usa `cargo fw --locked`. Para recuperar la versión completa
usa `cargo fw --locked --features charging-logs`. El instalador USB sigue
usando la opción independiente `usb-install` en ambos casos.

## Pantalla

La interfaz usa siempre la letra grande y suaviza las cinco fuentes. Los textos largos conservan el ajuste automático para que quepan. La última fila de Settings es CALIBRATION en Lite y CHARGING LOGS en la versión completa. El firmware ignora la preferencia de tamaño de versiones anteriores y conserva los demás ajustes.

Los textos pequeños usan la letra t0 de 12 px en negrita, de la misma familia que las de 14 y 16 px, con la «a» de dos pisos. Ocupa lo mismo que ProFont 12, la que usaba antes, por lo que todo cabe en el mismo sitio.

- Los listados de información muestran seis filas con letra de 16 px en negrita. Cada sección usa una sola letra, según su fila más larga: 14 px si pasa de 27 caracteres y 12 px a partir de 32. Pulsa OK para desplazarte y usa las flechas. En CHARGER no mantengas OK para hacer scroll, una pulsación larga inicia un escaneo.
- Se amplían las filas de ajustes y los campos cortos de corriente y potencia de los selectores. También crecen los rangos PPS, AVS y QC 3.0, la salida de esos selectores y las ayudas que tienen espacio. Las ayudas inferiores tienen como máximo 28 caracteres para verse con letra de 16 px. Solo las tres de los ajustes de RIPPLE, que indican el ajuste siguiente y el reinicio, usan 14 px.
- **Overview** muestra la tensión, la corriente y la potencia en tres líneas con letra de 27 px y tres decimales (mV, mA y mW), sin recuadros, y abajo una línea con el protocolo, las flechas de sentido y el punto de actividad. La versión completa muestra REC en la cabecera mientras graba. Para que quepa, Overview no muestra ayuda inferior ni el cuadro MAX. Los máximos se siguen registrando y guardando en las capturas, y mantener OK los reinicia. STATS muestra el máximo del intervalo de Graph.
- **ENERGY** sigue el mismo diseño: carga (Ah), energía (Wh) y tiempo en tres líneas grandes sin recuadros. Un total demasiado largo se desplaza a la derecha y, si aun así no cabe, usa letra de 19 px. Al mantener OK, el fondo de las líneas se llena de izquierda a derecha hasta reiniciar. La ayuda inferior indica cómo se guardan los totales, por ejemplo **hold OK reset  save 30s**.
- Graph dedica 96 filas de píxeles a la curva al navegar por pestañas y 83 al editar o elegir grupo. La escala, la magnitud y el intervalo siguen encima. Pulsa la flecha derecha desde Graph para ver STATS y la izquierda para volver. Si estás ajustando la gráfica, pulsa primero Back para salir del ajuste. STATS muestra NOW y MAX para el mismo intervalo, con una fila para tensión, otra para corriente y otra para potencia. La pestaña siguiente es Ripple.
- RIPPLE muestra la señal en una cuadrícula de 8 × 4 divisiones. Hay 96 píxeles de altura entre los extremos y 80 al editar o elegir grupo. Se ven RUN/HOLD, la escala vertical y la base de tiempo. OK abre los ajustes y pasa de tiempo a escala y luego a RUN/HOLD. Usa las flechas para cambiar el ajuste y Back para volver a la curva grande. Un OK mantenido dentro del ajuste restaura los valores iniciales.
- Pulsa la flecha derecha desde RIPPLE para ver FFT. Allí se muestran el pico a pico, RMS, las tres frecuencias principales cuando están disponibles, el espectro y la tensión y corriente del bus. Las barras indican intensidad relativa y miden 2 píxeles de ancho. Debajo hay una cuadrícula como la de Graph: cada fila equivale a un cuarto del pico más fuerte y cada columna a un paso redondo de frecuencia, marcado también bajo el eje. La ayuda inferior indica su valor, por ejemplo **100kHz/div**. La izquierda vuelve a RIPPLE. HOLD conserva la captura al cambiar entre las dos pestañas. La tensión y corriente del bus siguen en directo. Al salir de ambas pestañas o cambiar la base de tiempo se reanuda la captura. Las imágenes ripple_screen.webp, ripple_edit.webp y ripple_fft.webp usan la misma señal simulada.
- El visor local recrea los listados en grande. El tamaño elegido en el momento de una captura no se guarda. El visor web original puede mostrar ocho líneas. Las dos imágenes belkin_1 y belkin_2 son ejemplos generados a partir de perfiles de una BPB029, sin mediciones nuevas.

## Arranque en passthrough (OFF/PASS)

El chip PD arranca con sus resistencias de pull-down conectadas. En passthrough el medidor las desconecta nada más arrancar, antes de leer los ajustes de la memoria flash y de iniciar los sensores. Tras un encendido lo hace en el mismo instante del reinicio, antes incluso de preparar la RAM y los relojes: lee solo dos registros del chip y, después, la tarea PD comprueba todos los demás. Así no le da tiempo a un cargador estricto a cortar la alimentación. Para escuchar la negociación PD, el medidor elige la línea CC con sus propias lecturas de tensión (las de la página Lines), sin conmutar el chip entre CC1 y CC2. Mientras las del medidor y las del dispositivo están conectadas a la vez, un cargador estricto puede interpretar que no hay ningún dispositivo y cortar la alimentación, lo que reinicia el medidor. En System, la fila **CC RD OFF** indica cuántos milisegundos tardó en desconectarlas desde que arrancó el firmware.

## Historial de Graph

En Graph, pulsa OK para seleccionar la magnitud, pulsa OK de nuevo y elige con las flechas 10s, 30s, 1, 2, 5, 10 o 30 minutos, 1h, 2h o 3h. Confirma con OK. Mantener OK borra el historial del gráfico.

Graph desplaza la señal según el reloj, a pasos de un píxel cuando la pantalla puede seguir el ritmo. En 10s son 23 píxeles por segundo. Se conservan las subidas y bajadas de los puntos que comparten columna y se refuerzan las pendientes pronunciadas. El refresco de pantalla no aumenta la frecuencia de muestreo.

La cuadrícula de Graph tiene 10 divisiones de tiempo y 5 de amplitud, con el cero en la base. En la vista completa se indican el fondo de escala y el valor de cada división vertical. Por ejemplo, con **20V 4V/div** y **10s**, cada cuadro equivale a 4 V de alto y a 1 segundo de ancho. La tercera línea desde el cero indica 12 V. La imagen graph_volts.webp muestra este ejemplo. La magnitud aparece en la cabecera con su inicial y su color: **P** (potencia), **V** (tensión) o **C** (corriente). Mientras la eliges con las flechas se muestra el nombre completo.

El historial empieza automáticamente y sigue en otras pantallas. Cambiar de intervalo conserva los datos.

- **10s y 30s** guardan 50 y 150 puntos. Cada punto conserva por separado los máximos de tensión, corriente y potencia leídos en 200 ms, antes de calcular los promedios. NOW muestra la última lectura y MAX el máximo de cada magnitud en la ventana. El sensor puede atenuar o perder transitorios breves. Las imágenes graph_10s.webp y graph_30s.webp ilustran picos simulados.
- **De 1min a 3h**. Los últimos diez minutos conservan un promedio por segundo. Las ventanas largas usan los máximos independientes de esos promedios en bloques de 30 segundos. El bloque en curso se actualiza cada segundo. Los tres máximos pueden corresponder a instantes distintos. NOW sigue mostrando el último segundo completado.
- Cada nuevo bloque sustituye al más antiguo de la ventana. En 2h hay 240 bloques y en 3h hay 360. Se incluye el bloque actual, por lo que la cobertura puede ser hasta 29 segundos inferior al intervalo indicado. En 3h cada cuadro horizontal equivale a 18 minutos, y la vista completa lo indica en la cabecera como **18min/div**. Los bloques sin lecturas se dejan vacíos. La pantalla agrupa varios puntos si hace falta para que entren en los 230 píxeles de ancho.
- El gráfico reside en RAM y se pierde al reiniciar. En la versión completa, para guardar una sesión aparte, mantén ambas flechas 0,5 s y comprueba REC. Charging Logs guarda muestras selectivas, con capacidad limitada. Detén la grabación y espera a que desaparezca REC antes de desenchufar. Guarda una copia de CHARGE LOG. La captura de Graph conserva los textos, no la curva completa.
- Las imágenes graph_2h.webp y stats_screen.webp muestran la misma sesión simulada con un pico al principio y un tramo sin lecturas. La imagen graph_3h.webp muestra una sesión simulada de tres horas.

## Antes de instalar

1. Comprueba que la compilación ha terminado correctamente y revisa las imágenes de la carpeta `pantallas`. Si vienes de la versión con registros, guarda antes las sesiones y capturas que quieras conservar. Con la grabación detenida y la salida desconectada, en OFF/PASS mantén ambas flechas mientras enchufas el medidor al PC y copia la unidad CHARGE LOG. Expulsa y desconecta.
2. Usa el flasher incluido junto con la imagen de **la misma compilación**. El instalador USB de dos etapas y su flasher comparten un identificador. No mezcles archivos de otras versiones. La compilación de Actions usa el identificador público del fork `Chrislna.github.io`.
3. Abre PowerShell en la carpeta del resultado extraído. Compara los SHA256 con el registro del trabajo de compilación o con una copia fiable de SHA256SUMS. Haz la simulación sin conectar el medidor.

```powershell
Get-FileHash .\firmware.X1C, .\flasher.exe -Algorithm SHA256
Get-Content .\SHA256SUMS
$hash = ((Get-Content .\SHA256SUMS | Where-Object { $_ -match '  firmware\.X1C$' }) -split ' ')[0]
.\flasher.exe --dry-run --image .\firmware.X1C --confirm-sha256 $hash
```

Si falla alguna comprobación, detente. Los controles de software no prueban que el equipo vaya a arrancar. Para instalar voluntariamente, deja la salida sin carga, conecta un único medidor al PC con cable de datos manteniendo **Back + OK** y sigue la [guía del proyecto](https://github.com/kralonur/kws-x1-standalone-rs/blob/7984e8af496e617aaad42e6d78a88662d89bd201/docs/flashing.md). Ejecuta en la misma sesión:

```powershell
.\flasher.exe --image .\firmware.X1C --confirm-sha256 $hash
```

Mantén el USB conectado hasta ver **Overview**, incluso si el programa indica que terminó la transferencia. Si el dispositivo no arranca, consulta la sección de recuperación de la guía y vuelve a una imagen conocida con su flasher. No conectes una carga mientras pruebes voltajes o perfiles.
