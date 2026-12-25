# KWS-X1 Large

Versión experimental para el KOWSI KWS-X1, basada en el proyecto de [kralonur](https://github.com/kralonur/kws-x1-standalone-rs) con los cambios del fork de Chrislna. No se ha probado en hardware. Conserva una versión que ya te funcione y su flasher.

## Revisión de EVENTS y CSV Lite

- El CSV guarda la media de todas las lecturas de cada intervalo de 3 s.
  Antes guardaba una lectura suelta y podía perder los consumos a pulsos.
  La primera fila sigue siendo la primera lectura. El formato no cambia y
  las sesiones ya guardadas se leen igual.
- Si la grabación está activa y dejan de llegar lecturas durante más de un
  segundo, REC pasa a NO DATA en amarillo, y la marca roja del resto de
  pantallas también se vuelve amarilla. En ese estado no se guarda nada.
- En EVENTS, un evento nuevo ya no sustituye al que estás mirando. Solo
  cambia su posición en el contador.
- Una caída (DIP) guarda la lectura más baja y su hora, no la primera. Reading
  muestra también la lectura anterior, por ejemplo 5.000 > 3.700V.
- Al final de INFO > SYSTEM, BUILD indica el commit exacto del firmware. Un
  signo + al final avisa de que se compiló con cambios sin confirmar.

Comprobado solo en el ordenador, sin probar en un medidor.

## COMPACT · revisión de DETAIL

Se mantienen los botones, las escalas, el muestreo y el formato de los
registros.

- EVENTS abre el intervalo que contiene la hora del suceso. Antes, un
  pico registrado a los 28,95 s podía enviar el cursor a los 29,00 s.
  Ahora elige el intervalo que comienza a los 28,80 s. Si el bloque ha
  caducado, muestra EXPIRED. Las lecturas antiguas siguen agrupándose
  con la resolución de AUTO. El máximo de un intervalo y el valor de un
  evento pueden ser distintos.
- AUTO deja de recorrer los huecos a la izquierda del comienzo de la sesión.
  Los huecos internos siguen cortando la línea. En HIST y con los cursores
  se lee directamente la copia congelada. El relleno de la gráfica y de
  la cuadrícula se recorta una sola vez por rectángulo.
- Los botones consultan las señales necesarias en una sola lectura protegida.
  Se mantiene el sondeo cada 10 ms y el comportamiento de OFF/PASS y ON/SINK.
  No cambia la negociación de protocolos.

Antes de actualizar, exporta el CSV que quieras conservar y guarda tu
firmware anterior. La verificación en el ordenador no incluye una prueba
de latencia, consumo o funcionamiento con un medidor real.

## DETAIL · vista en directo de los últimos 10, 30 o 60 segundos

En GRAPH, con POWER seleccionado, pulsa OK una vez y luego la flecha
izquierda para entrar en W-DETAIL. Si sigues pulsando izquierda, verás
A-DETAIL y V-DETAIL. Cada vista amplía el tramo más reciente y adapta
la altura de la curva al mínimo y al máximo de ese tramo.

1. Desde el selector de magnitud pulsa OK para seleccionar el tiempo.
2. Usa las flechas para elegir 10s, 30s o 60s. La primera vez empieza en
   60s. Pulsa OK de nuevo para ocultar el selector.
3. Para volver desde W-DETAIL en directo a POWER, pulsa OK y derecha.
   BACK cierra el selector. Se recupera el tiempo anterior de la vista
   normal, incluido AUTO si estaba seleccionado.

Las tres vistas DETAIL comparten la última duración elegida hasta apagar
el medidor. El selector de tiempo normal se mantiene independiente.

Cada división horizontal representa 1, 3 o 6 segundos, respectivamente.
El medidor guarda el máximo de cada magnitud en intervalos de 200 ms.
Las ventanas contienen hasta 50, 150 o 300 puntos. La vista convencional
de 1min usa medias de un segundo. En DETAIL, la parte izquierda permanece
vacía mientras se reúne la primera ventana. Si hay un pico grande, la
escala se adapta de nuevo cuando ese pico sale por la izquierda.

Para comparar dos puntos, mantén OK dentro del selector. En la gráfica
en directo, OK + derecha abre HIST y OK + izquierda abre el CSV guardado.
Los cambios de vista conservan el historial, los eventos y el estado de
grabación. Mantener OK solo en directo sigue borrando el historial.

Prueba rápida con una carga que tarda en arrancar. Deja unos segundos
sin consumo, conecta la carga y espera a que se estabilice. Cambia de
POWER a W-DETAIL con 10s. Tras diez segundos de consumo estable, las
pequeñas oscilaciones ocuparán más altura. Al volver a POWER con AUTO
podrás ver también el inicio de la carga.

## INSTRUMENTS · versión de prueba sobre CHARGER REFRESH

Esta variante usa PD-only y conserva la exportación CSV. Las siete mejoras
se activan juntas al compilar con cargo fw-lab --locked. Si preparas los
instaladores por separado, usa --features instruments para el normal y
--features instruments,usb-install para el USB. Usa la misma identidad
KWS_INSTALLER_MANUFACTURER al compilar el instalador USB y el flasheador.

### Aviso de posible fin de carga

La salida USB permanece alimentada en todo momento. El firmware no abre
VBUS ni cambia el contrato PD al detectar consumo bajo. Desenchufar la
carga, pasar a reposo o interrumpir temporalmente la carga pueden generar
el mismo aviso. El medidor no conoce el porcentaje de la batería.

En OFF/PASS y con una carga normal, comprueba los siguientes pasos.

1. Abre STATS, pulsa OK y luego derecha. En SESSION, WAIT cambia a ARMED
   después de 5 s a 40 mA o más con los ajustes iniciales.
2. Al bajar de 30 mA empieza la cuenta de 60 s. Una lectura de 30 mA o
   más, una lectura inválida o un hueco de más de 500 ms la interrumpen.
   Arrancar con 22 mA constantes no basta para activar el aviso.
3. Al terminar la cuenta, SESSION muestra DONE? y EVENTS guarda el evento.
   OVERVIEW muestra CHARGE COMPLETE? y la gráfica en directo avisa unos
   segundos. Si el consumo se recupera hasta el umbral de rearme durante
   5 s, se retira el aviso y aparece RESUME en el registro.

Para cambiar los ajustes, entra en STATS, pulsa OK y luego izquierda.
Pulsa OK para editar y avanzar de fila, usa las flechas para cambiar el
valor y BACK para salir de la edición. Los cambios se aplican al momento
y se pierden al apagar. No generan escrituras adicionales en flash.

- End below admite OFF y 10, 20, 30, 50, 100 o 200 mA. El margen para
  armar o reanudar es el mayor entre 10 mA y el 25 % entero del umbral.
- Low for admite 15, 30, 60, 120 o 300 s. Cambiar el umbral o el tiempo
  reinicia la detección. Para una prueba rápida puedes elegir 15 s.
- Pause timer está en NO de fábrica. YES pausa el cronómetro de ENERGY
  mientras esté activo el aviso. La energía, la carga acumulada, la curva,
  la medición y el CSV siguen contabilizándose.
- Power over fija el umbral del porcentaje de tiempo, inicialmente 5 W.
  Al cambiarlo se reinicia únicamente ese porcentaje.
- Dim after baja el brillo al 20 % tras 120 s. Se puede desactivar o elegir
  30, 60, 120, 300 o 600 s. Una tecla recupera el brillo y conserva su
  función habitual. El aviso también recupera el brillo.

### STATS y eventos

Desde STATS pulsa OK y usa las flechas para recorrer DIPS, SESSION,
ENERGY, EVENTS y los ajustes anteriores. BACK regresa. Mantener OK en
SESSION o ENERGY dentro de STATS reinicia esta sesión y sus eventos.
Los acumulados de la pestaña principal ENERGY y el CSV son independientes.
En DIPS la pulsación larga reinicia solo el detector de caídas.

- SESSION muestra la media de potencia ponderada por tiempo, segundos
  activos y en reposo y porcentaje de tiempo sobre el umbral. El tiempo
  activo exige que ambas lecturas alcancen End below, o 1 mA si está en OFF.
- ENERGY muestra mWh de sesión, minuto en curso y tres minutos previos.
  Los intervalos parten de la primera muestra. Los huecos sin datos no
  se interpolan. Estas estadísticas usan lecturas válidas de la sesión.
- EVENTS guarda en RAM los últimos 16 eventos. Incluye caídas de tensión,
  saltos de corriente de al menos 100 mA hasta más de 100 mA agrupados en
  1,5 s, cambios de tensión de al menos 0,75 V estables unos 300 ms,
  posible fin de carga y reanudación. Uptime es el tiempo desde el arranque.
  Pulsa OK, izquierda para ver eventos anteriores o derecha para volver a
  los recientes. Con AUTO, otro OK abre la curva congelada de V o A con el
  cursor A cerca del suceso. El histórico pierde resolución con el tiempo.
  EXPIRED indica que no se conserva un punto utilizable. BACK sale.

### GRAPH, RIPPLE y SYSTEM

- GRAPH añade A-ZOOM y W-ZOOM tras CURRENT. Los límites verticales se
  expresan en mA o mW. La ampliación es visual y no cambia el muestreo.
- En RIPPLE, OK recorre tiempo, escala, RUN/HOLD, flanco, nivel y SINGLE.
  Usa las flechas para seleccionar AUTO, RISE o FALL. El nivel es relativo
  a la media de la captura, de -500 a +500 mV en pasos de 5 mV. Al moverlo
  en AUTO pasa a RISE. En SINGLE pulsa derecha para armar o rearmar, e
  izquierda para volver al directo. SHOT congela la primera captura con
  disparo válido. El disparo manual necesita la referencia del ADC. Solo
  detecta cruces dentro de cada captura y puede omitir pulsos entre ellas.
- Al final de INFO > SYSTEM, INSTRUMENTS indica MHz, segundos desde el
  arranque, FPS de la vista actual, RAM estática con el framebuffer,
  flash de aplicación sin comprimir y el commit (BUILD). KEY-FRAME mide
  desde la detección de una tecla ya filtrada hasta el final de la primera
  transferencia de pantalla posterior. No mide el tiempo físico del botón.
  BUTTON GAP y RESET siguen en sus secciones habituales.

## PD-only

La imagen PD-only se compila con `cargo fw-pd --locked`. Para compilar la versión
con todos los protocolos sigue disponible `cargo fw --locked`. Si compilas los
dos instaladores por separado, añade `--features pd-only` al normal y
`--features pd-only,usb-install` al instalador USB. El empaquetador elige el
formato que cabe en la imagen. Consulta [la guía de instalación](docs/flashing.md).

En ON/SINK y con la salida libre, TRIGGER recorre PD PROFILES, PPS y AVS.
CHARGER muestra los perfiles y sus vatios. OFF/PASS conserva la escucha PD y
bloquea los disparadores. Usa las pruebas activas solo con la salida libre.

- Con una oferta PD recibida, mantén OK medio segundo en CHARGER para
  reiniciar el escaneo PD, incluida la consulta EPR cuando corresponda.
  Suelta los botones tras cada escaneo. La pantalla vuelve a CAPABILITIES
  y puedes cambiar de pestaña con las flechas. OK corto permite desplazarte.
- Para la prueba especial de 5 A, enchufa directamente el macho del medidor
  al cargador y mantén OK + izquierda medio segundo en CHARGER. El medidor
  anuncia una identidad de cable de 5 A manteniendo el contrato de 5 V.
  No mide la capacidad de un cable externo ni aplica una carga de 5 A.
  La oferta puede mostrar perfiles distintos de los del escaneo normal.
- En 5A TEST, la navegación queda limitada a esa pantalla. BACK termina la
  prueba y reinicia al resumen. OK largo inicia un escaneo PD normal y vuelve
  a CHARGER. La prueba nunca se encadena con el siguiente escaneo.

Se omiten las pruebas y la identificación de QC 2.0, QC 3.0, SCP, FCP y AFC.
LINES sigue midiendo D+, D−, CC1 y CC2. Se conservan las indicaciones básicas
de USB-C y de divisores resistivos. Si el medidor se perdió la negociación,
la tensión por sí sola ya no se etiqueta como PD. La carga conectada puede
seguir negociando por su cuenta. Al arrancar se ignoran los modos QC y
resultados antiguos sin cambiar el formato de los ajustes.

Pruebas específicas de esta variante

```powershell
cargo test --locked -p firmware-core --features pd-only --lib --tests
cargo test --locked -p log-viewer --features pd-only --lib --example screens
```

## Versiones

La versión predeterminada es Lite. Mantiene las gráficas de tres horas, ENERGY MEMORY,
PD Sniff en directo y la instalación por USB. Incluye CSV Lite para una sesión.
La versión completa conserva las sesiones múltiples, los eventos PD, las
capturas de pantalla y la unidad USB CHARGE LOG.

Para compilar Lite usa `cargo fw --locked`. Para recuperar la versión completa
usa `cargo fw --locked --features charging-logs`. El instalador USB sigue
usando la opción independiente `usb-install` en ambos casos.

## Respuesta de los botones en GRAPH

La gráfica agrupa el relleno por columna y conserva cada transición de la
línea. Pulsar una flecha ya no provoca por sí solo un redibujado antes de
soltarla. No se han cambiado la cadencia de muestreo ni los atajos.

Para probarlo, deja AUTO en directo al menos 10 minutos. Pulsa OK una vez
y cambia de curva con toques cortos separados. Desde POWER, la flecha
izquierda debe mostrar CURRENT y la derecha debe volver a POWER. Hacia la
derecha, la secuencia es POWER, VOLTAGE, ZOOM, CURRENT y POWER.

## Potencia por perfil de carga

En INFO, abre CHARGER y busca CAPABILITIES. Pulsa OK para desplazarte con
las flechas. La última columna indica los vatios máximos de cada perfil,
redondeados a dos decimales. El consumo instantáneo se consulta en Overview.
En PASS también se ven en CHARGER OFFER si se captura la oferta.

- FIX y VAR usan la tensión máxima y la corriente anunciada.
- PPS usa la tensión máxima y la corriente del perfil. Si el cargador marca
  el perfil como limitado, se aplica también el límite SPR PDP. Cuando
  falta ese dato se muestra LIM.
- AVS compara la potencia de los tramos hasta 15 V y hasta 20 V. Por ejemplo,
  3/3.25A significa 3 A en el primer tramo y 3,25 A en el segundo.
- EAVS y BAT muestran la potencia declarada por el cargador.
- El asterisco identifica una oferta ampliada que requiere un cable de 5 A.

La pantalla es informativa. Los límites de solicitud del medidor se mantienen.

## Guía de atajos en el medidor (Lite)

Desde Overview, pulsa BACK hasta ver SETTINGS. Con BRIGHTNESS seleccionado,
pulsa ← una vez para saltar a SHORTCUTS y abre la guía con OK.

Las flechas recorren las diez páginas. OK avanza y BACK regresa a la fila
SHORTCUTS. Desde la primera página, ← lleva directamente a la última, con
los atajos de arranque. La guía muestra las teclas en azul y la acción en
blanco. Las combinaciones de botones están desactivadas mientras la lees.
Si ya estabas grabando, REC continúa.

Los atajos de GRAPH se usan en la pestaña en directo, sin abrir el selector.
La página de arranque se aplica solo al conectar el medidor al ordenador.
Con el medidor encendido, OK + → en GRAPH abre HIST. Al conectarlo al PC,
esa misma combinación abre la confirmación de borrado del CSV.

## Escala AUTO

GRAPH arranca en AUTO. Para usar una escala fija, pulsa OK dos veces,
selecciona el tiempo con las flechas y confirma con OK. AUTO está entre
3h y 10s. Cambiar de escala conserva los datos de la sesión.

AUTO aprovecha todo el ancho para la sesión desde la primera lectura o desde
el último reinicio de la gráfica. El tiempo incluye los huecos sin mediciones.
Cada cuadro horizontal representa una décima parte del intervalo mostrado.
Por ejemplo, con AUTO 5m cada cuadro abarca 30 segundos. Al alcanzar las
tres horas, la ventana avanza y muestra las últimas tres horas.

AUTO conserva un máximo por magnitud cada 200 ms en los últimos 60 s
y en la fracción de segundo en curso. Cada segundo pasa a su media cuando
sale entero de ese tramo. Hasta los 10 min de antigüedad se usan medias de
1 s. El tramo más antiguo conserva máximos de esas medias en bloques de
hasta 30 s. Un pico breve puede bajar al promediarse. En sesiones largas
varios puntos pueden compartir un píxel. Usa HISTORY para ampliar la zona.

Los cursores A/B congelan también la escala de tiempo. HISTORY se abre con
el menor intervalo fijo de al menos un minuto que cubra la sesión. BACK
vuelve a AUTO. Cambiar de escala conserva los datos y la grabación CSV.
Mantener OK en GRAPH en directo borra el historial de la gráfica y reinicia
su tiempo. La grabación CSV es independiente.

## HISTORY en GRAPH (Lite)

Con el medidor ya encendido, entra en GRAPH y mantén **OK + →** medio segundo.
La cabecera HIST muestra el valor seleccionado. La gráfica se congela mientras
continúan las mediciones y la grabación CSV si estaba activa. El tiempo negativo
se mide desde el punto más reciente de la captura. Si aún no hay datos, vuelve al
directo con BACK, espera unos segundos y entra de nuevo.

- **← / →** van al punto anterior o siguiente. Mantén pulsado para avanzar deprisa.
- **OK** amplía alrededor del punto elegido. El ciclo es 3 h, 2 h, 1 h, 30 min,
  10 min, 5 min, 2 min, 1 min y vuelta a 3 h. Desde 10 o 30 s se entra en 1 min.
- **OK largo dentro de HIST** abre A. Pulsa OK para colocar B, muévelo con
  las flechas y pulsa OK para volver a HIST en B. Desde el cursor A de una
  curva normal de 1 min o más también puedes mantener OK para abrir HIST.
- **BACK** vuelve al directo con la escala anterior.

En AUTO, el pie indica 200ms/pt en el tramo reciente. El resto de los
últimos 10 min conserva medias de 1 s. Antes quedan máximos de esas
medias por bloques de 30 s, hasta unas 3 h. Cada escalón antiguo muestra el
máximo del bloque. El tiempo marca su inicio. Ampliar no recupera los detalles
internos ni la duración de un pico. HISTORY consulta la RAM de esta sesión.

**Importante.** Mantener OK solo en GRAPH en directo borra el historial.
OK + → durante el arranque abre la confirmación de borrado del CSV.

## Ver la curva guardada (Lite)

1. Para conservar una sesión, mantén las dos flechas medio segundo en
   GRAPH en directo o en Overview. Comprueba que aparece REC en Overview
   o la marca roja en GRAPH. Repite el gesto en directo para parar.
2. Incluso después de un corte de corriente, enciende el medidor normalmente,
   ve a GRAPH en directo y mantén OK + ← medio segundo. La cabecera CSV
   identifica la vista guardada. Si aparece NO SAVED CSV no hay filas válidas.
3. Usa ← o → para cambiar entre potencia, voltaje y corriente. BACK u OK
   vuelve al directo con la misma magnitud y escala que antes.

El visor utiliza las mismas filas que el CSV de Excel, con una media cada
3 s y huecos si faltan muestras. La apertura del visor no escribe en flash.
Las dos flechas juntas no cambian la grabación dentro del visor. Si estaba
activa, continúa hasta que la pares en directo, se llene o se corte la corriente.
Tras un corte se conservan las filas confirmadas. La última puede quedar
incompleta. La grabación no se reanuda sola ni se mezcla con la nueva sesión.
La curva con detalle de 200 ms solo existe en RAM y se pierde al apagar.

## CSV Lite

Mantén **← + →** medio segundo para grabar y repite para parar. Aparece REC
en rojo en Overview y una marca roja en el resto de pantallas. Se guarda la
primera lectura y después, cada tres segundos, la media de las lecturas desde
la fila anterior. Los fallos de lectura pueden dejar saltos de tiempo. Si la
marca pasa a amarillo (NO DATA en Overview), no llegan lecturas y no se está
guardando nada. El fichero contiene segundos transcurridos, voltios,
magnitud de la corriente en amperios y vatios. La potencia se calcula al
exportar multiplicando las medias de tensión y corriente. El registro es independiente
de la escala y de los cursores de GRAPH.

Con los cinco sectores libres caben 5.115 lecturas, unas 4 h 15 min. Los
sectores con datos anteriores se respetan y reducen la capacidad. Al llenar
el espacio se detiene la grabación. Una sesión guardada bloquea otra hasta
que la borres. Cada fila se verifica por separado. Tras perder alimentación
se pueden leer las filas completas y la grabación no se reanuda sola.

1. Detén la grabación y desconecta el medidor. Deja la salida vacía y pon
   OFF/PASS. Usa un cable de datos y un puerto USB de 5 V del ordenador.
2. Conecta manteniendo **← + →**. Copia MEDIDAS.CSV desde la unidad de solo
   lectura KWS CSV. En Excel usa delimitador punto y coma y configuración
   regional de España. Expulsa la unidad y desconecta.
3. Solo si ya tienes copia y quieres borrar la sesión, vuelve a conectar
   manteniendo **OK + →**. Suelta ambos botones y, al ver la pregunta,
   mantén OK solo dos segundos. BACK cancela. Espera a CSV CLEARED.

**BACK + OK** al conectar sigue siendo el arranque para instalar firmware.

## Pantalla

La interfaz usa siempre la letra grande y suaviza las cinco fuentes. Los textos largos conservan el ajuste automático para que quepan. La última fila de Settings es SHORTCUTS en Lite y CHARGING LOGS en la versión completa. El firmware ignora la preferencia de tamaño de versiones anteriores y conserva los demás ajustes.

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

En Graph, pulsa OK para seleccionar la magnitud, pulsa OK de nuevo y elige con las flechas AUTO, 10s, 30s, 1, 2, 5, 10 o 30 minutos, 1h, 2h o 3h. Confirma con OK. Mantener OK en directo borra el historial del gráfico.

Graph desplaza la señal según el reloj, a pasos de un píxel cuando la pantalla puede seguir el ritmo. En 10s son 23 píxeles por segundo. Se conservan las subidas y bajadas de los puntos que comparten columna y se refuerzan las pendientes pronunciadas. El refresco de pantalla no aumenta la frecuencia de muestreo.

La cuadrícula de Graph tiene 10 divisiones de tiempo y 5 de amplitud, con el cero en la base. En la vista completa se indican el fondo de escala y el valor de cada división vertical. Por ejemplo, con **20V 4V/div** y **10s**, cada cuadro equivale a 4 V de alto y a 1 segundo de ancho. La tercera línea desde el cero indica 12 V. La imagen graph_volts.webp muestra este ejemplo. La magnitud aparece en la cabecera con su inicial y su color: **P** (potencia), **V** (tensión) o **C** (corriente). Mientras la eliges con las flechas se muestra el nombre completo.

El historial empieza automáticamente y sigue en otras pantallas. Cambiar de intervalo conserva los datos.

- **10s y 30s** guardan 50 y 150 puntos. Cada punto conserva por separado los máximos de tensión, corriente y potencia leídos en 200 ms, antes de calcular los promedios. NOW muestra la última lectura y MAX el máximo de cada magnitud en la ventana. El sensor puede atenuar o perder transitorios breves. Las imágenes graph_10s.webp y graph_30s.webp ilustran picos simulados.
- **De 1min a 10min** se muestra un promedio por segundo. NOW sigue mostrando el último segundo completado.
- **30min, 1h, 2h y 3h** conservan los mismos 600 promedios de los últimos diez minutos. Cada vista añade a la izquierda los datos anteriores en bloques de hasta 30 segundos. En total hay 640, 700, 820 y 940 puntos respectivamente. Los cursores A/B usan los tiempos de la curva congelada, también al cruzar el límite de los diez minutos.
- Cada segundo que sale de los diez minutos recientes pasa al bloque correspondiente. Cada bloque conserva los máximos independientes de tensión, corriente y potencia de los promedios de un segundo. Pueden corresponder a instantes distintos. Una bajada breve puede quedar oculta en un bloque. Los bloques sin lecturas se dejan vacíos. Como se incluye el bloque en curso, la cobertura puede ser hasta 29 segundos inferior al intervalo indicado.
- La pantalla agrupa varios puntos en cada una de sus 230 columnas. En 1h caben unos 16 segundos por píxel y en 3h unos 47. Los cambios rápidos pueden verse como líneas verticales. En 3h cada cuadro horizontal equivale a 18 minutos, y la vista completa lo indica en la cabecera como **18min/div**.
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
