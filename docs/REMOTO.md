# Controlar Profito desde el móvil

Profito es tu bot en tu ordenador (o en tu servidor). El móvil es solo un **mando a distancia**: Pausar, Vender todo, vender una moneda
y cambiar el riesgo. **No pasa nada por servidores de Profito** (no existen). Retirar dinero, activar el dinero real y ver la frase de
respaldo **solo se pueden hacer en el ordenador**, aunque el móvil esté conectado.

## En casa (mismo Wi-Fi)

1. En el ordenador: menú del icono del móvil (barra superior) > **Conectar móvil** > *Activar y mostrar el código*.
2. Con el móvil, abre la cámara y escanea el código. Se abre Profito en el navegador: pone **"Conectado a tu ordenador"**.
3. Instálalo como app (opcional): **iPhone**, Safari > Compartir > *Añadir a pantalla de inicio*. **Android**, Chrome > menú > *Instalar app*
   (o la app de Profito para Android: *Pegar enlace* y pega el enlace que muestra el ordenador al pulsar *Copiar*).
4. En el ordenador puedes ver los móviles conectados y **Desconectar** cualquiera al instante. *Desactivar Conectar móvil* cierra el puerto.

Mientras *Conectar móvil* está activo, el ordenador escucha en tu red local (puerto 8788) y solo atiende a móviles emparejados. Si lo
desactivas, no escucha nada. El código del QR vale 2 minutos y se usa una sola vez.

**Límites honestos de la red de casa** (el detalle está en [SECURITY.md](../SECURITY.md)): sin HTTPS, alguien con acceso a tu Wi-Fi podría
*ver* tus saldos y operaciones al pasar (no puede mandar órdenes ni emparejarse sin el código). Si tu Wi-Fi es compartido o de invitados,
usa uno de los métodos de abajo. Si el router cambia la dirección del ordenador (DHCP), el icono de la pantalla de inicio deja de
encontrarlo: reserva una IP fija para el ordenador en el router, o usa Tailscale (abajo).
El ordenador tiene que estar encendido y con Profito abierto; si se duerme, el móvil dirá *"No encuentro tu ordenador"*.

## Fuera de casa

Necesitas que el móvil llegue al puerto 8788 del ordenador **sin abrirlo a Internet**. Dos formas gratuitas con **tu propia cuenta**
(Profito no pone nada y no ve nada):

### Opción A: Tailscale (recomendada: privada y sencilla)

1. Crea una cuenta gratis en tailscale.com e instala Tailscale en el ordenador y en el móvil (misma cuenta). Es una red privada cifrada
   entre tus dispositivos; nada se publica en Internet.
2. En el ordenador, anota su nombre MagicDNS (`mi-mac.tu-red.ts.net`) en la app de Tailscale.
3. En `profito.toml`:
   ```toml
   [remote]
   enabled = true
   public_url = "http://mi-mac.tu-red.ts.net:8788"
   ```
   Reinicia Profito. Ahora **Conectar móvil** muestra un QR con esa dirección. Escanéalo con el móvil (con Tailscale activado).
4. Opcional, HTTPS real con certificado (hace instalable la app sin avisos y activa el modo sin conexión): habilita HTTPS en la consola de
   Tailscale y ejecuta `tailscale serve --bg --https=443 http://127.0.0.1:8788` (la sintaxis cambia entre versiones: mira
   `tailscale serve --help`). Pon `public_url = "https://mi-mac.tu-red.ts.net"`.

El tráfico va cifrado por WireGuard aunque la dirección sea `http://`. En un servidor (VPS) es igual: instala Tailscale en el servidor.

### Opción B: Cloudflare Tunnel (necesita un dominio en tu cuenta Cloudflare gratuita)

1. Instala `cloudflared` en el ordenador/servidor y entra con tu cuenta: `cloudflared tunnel login`.
2. `cloudflared tunnel create profito` y `cloudflared tunnel route dns profito profito.tu-dominio.com`.
3. `cloudflared tunnel run --url http://127.0.0.1:8788 profito`.
4. En `profito.toml`:
   ```toml
   [remote]
   enabled = true
   public_url = "https://profito.tu-dominio.com"
   client_ip_header = "cf-connecting-ip"     # límites de peticiones por cliente real, no por el túnel
   ```
5. Aquí la dirección **sí es pública en Internet**: cualquiera puede ver la página, pero solo un móvil con el código de un solo uso puede
   emparejarse y cada orden va firmada. Para una capa extra, activa Cloudflare Access (gratis hasta 50 usuarios) delante de esa dirección.
   Cloudflare ve el tráfico (es HTTPS entre el móvil y Cloudflare, y entre Cloudflare y tu túnel): confía en ello solo si te vale.
   Un túnel rápido sin cuenta (`cloudflared tunnel --url ...`) también funciona para probar, pero la dirección cambia cada vez.

## Android

El APK de la página de [Releases](https://github.com/uor6780/profito/releases/latest) es el mismo mando, en una app. No lleva agentes dentro
(un móvil se duerme y Android cierra las apps en segundo plano: el bot dejaría de vigilar tus monedas): déjalos en el ordenador o en un
servidor. Verifica la descarga con `SHA256SUMS.txt`. Instálalo permitiendo "instalar apps de esta fuente"; no está en Google Play.

## Más adelante (no está hecho)

Conexión directa móvil-ordenador desde cualquier red, sin túnel de nadie, con [iroh](https://iroh.computer) (QUIC cifrado de extremo a
extremo, relays públicos gratuitos que no leen el tráfico). No se ha construido: el navegador del iPhone no tiene un cliente iroh y haría
falta una app nativa (99 USD/año de Apple). Hasta entonces, Tailscale o Cloudflare Tunnel.
