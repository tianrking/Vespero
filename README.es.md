<div align="center">
  <img src="assets/vespero-mark.svg" width="104" alt="Símbolo de Véspero">
  <h1>Véspero</h1>
  <p><em>Una luz. Todos los rumbos.</em><br><sub>Un punto sereno entre la conexión y su horizonte.</sub></p>
  <p><strong>Un controlador de salidas autogestionado y extensible, detrás de un único proxy estable.</strong></p>
  <p>
    <img alt="Rust 2024" src="https://img.shields.io/badge/Rust-2024-CE412B?style=flat-square&logo=rust&logoColor=white">
    <img alt="Tokio" src="https://img.shields.io/badge/Tokio-async-3A6EA5?style=flat-square&logo=rust&logoColor=white">
    <img alt="Axum" src="https://img.shields.io/badge/Axum-0.8-6F5BD3?style=flat-square&logo=rust&logoColor=white">
    <img alt="React 19" src="https://img.shields.io/badge/React-19-087EA4?style=flat-square&logo=react&logoColor=white">
    <img alt="TypeScript 5" src="https://img.shields.io/badge/TypeScript-5-3178C6?style=flat-square&logo=typescript&logoColor=white">
    <img alt="OpenAPI 3.1" src="https://img.shields.io/badge/OpenAPI-3.1-6BA539?style=flat-square&logo=openapiinitiative&logoColor=white">
    <img alt="Linux" src="https://img.shields.io/badge/Linux-first-FCC624?style=flat-square&logo=linux&logoColor=111111">
    <img alt="Windows" src="https://img.shields.io/badge/Windows-supported-0078D4?style=flat-square&logo=windows11&logoColor=white">
    <a href="https://github.com/tianrking/Vespero/actions/workflows/deb.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/tianrking/Vespero/deb.yml?branch=main&style=flat-square&label=CI&labelColor=082831"></a>
  </p>
  <p>
    <a href="README.md">English</a> ·
    <strong>Español</strong> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

> La conexión permanece. Solo se mueve el horizonte.

Véspero vive entre el proxy que ya conoces y la red que hay más allá. El cliente conserva una sola dirección HTTP/SOCKS5; la consola web o la API decide por dónde salen las **nuevas conexiones TCP**: la red del servidor, un túnel de VPNGate o un circuito Tor limitado a un país.

Es un plano de control de salida, no otro protocolo de cliente. No promete anonimato ni vuelve a implementar Tor u OpenVPN.

<p align="center">
  <img src="assets/screenshots/control-deck.png" alt="Panel de Véspero con Tor seleccionado como salida activa" width="100%">
  <br><sub>Un relay. Tres clases de horizonte. El proveedor activo y la IP observada siempre a la vista.</sub>
</p>

## Una dirección, muchos horizontes

| Lo que permanece | Lo que puede cambiar |
| --- | --- |
| La configuración del cliente | El proveedor de salida |
| El relay `127.0.0.1:19080` | Direct, VPNGate o Tor |
| El contrato HTTP/SOCKS5 | País, nodo y política de ruta |
| Las conexiones ya establecidas | Solo las conexiones nuevas |
| La superficie de automatización | La ruta que existe detrás |

El cambio es deliberadamente sereno: las conexiones existentes terminan sobre el socket que ya poseen; las aceptadas después usan la ruta nueva. Si el proveedor elegido no puede quedar listo, Véspero cierra el paso en vez de dejar escapar tráfico nuevo silenciosamente por Direct.

## Lo que ya es real

- Un relay TCP HTTP y SOCKS5 estable, con autenticación usuario/contraseña opcional y límite de conexiones.
- Cambio en tiempo de ejecución entre Direct, VPNGate y un proceso Tor administrado y exclusivamente cliente.
- Una consola web cuidada para identidad del proveedor, país, IP de salida, salud, filtros, política e historial de eventos.
- Una superficie OpenAPI 3.1 tipada, con Swagger UI integrado para personas, scripts y agentes.
- Actualización del catálogo VPNGate, sondeos paralelos, favoritos, política por país/tipo de IP, lista temporal de fallos, watchdog y DNS ligado al túnel.
- Paquetes Debian, integración con systemd, distribución para Windows y compatibilidad con despliegues `VGL_*` existentes.

## La ruta, de un vistazo

```mermaid
flowchart LR
    Client["Cliente sin cambios"] --> Front["sing-box · Mihomo · Hysteria 2<br/>navegador · agente"]
    Front -->|"HTTP / SOCKS5"| Relay["Relay Véspero<br/>127.0.0.1:19080"]

    Console["Consola web"] --> Control["Controlador de salida"]
    API["OpenAPI 3.1"] --> Control
    Control -. "selección atómica" .-> Relay

    Relay --> Choice{"Ruta para una<br/>conexión nueva"}
    Choice --> Direct["Direct<br/>red del servidor"]
    Choice --> VPN["VPNGate<br/>interfaz OpenVPN ligada"]
    Choice --> Tor["Tor<br/>SOCKS ascendente local"]

    classDef core fill:#082f36,stroke:#45d5c1,color:#f6fffd,stroke-width:2px;
    classDef control fill:#e9faf6,stroke:#159b8c,color:#082f36;
    classDef provider fill:#fffaf0,stroke:#ff8e72,color:#34251e;
    class Relay core;
    class Console,API,Control control;
    class Direct,VPN,Tor provider;
```

El camino de datos y el de control permanecen separados. Hysteria 2, sing-box o Mihomo siguen ocupándose del transporte que ve el cliente; Véspero gobierna la salida detrás de su proxy superior local.

## Proveedores

| Proveedor | Identidad en la interfaz | Selección | Camino de ejecución |
| --- | --- | --- | --- |
| Direct | `LOCAL` | Un clic | Red del servidor |
| VPNGate | `COMMUNITY` | Nodo, país, favoritos o política automática | Proceso OpenVPN administrado y sockets ligados a su interfaz |
| Tor | `NETWORK · TCP` | Automático o código ISO del país | Tor exclusivamente cliente administrado y encadenamiento SOCKS5 |

Todos convergen en un modelo interno pequeño: `Direct`, `Interface` o `SOCKS5 upstream`. Ahí se conecta el siguiente proveedor; ni los clientes ni el relay estable necesitan aprender nada nuevo.

<p align="center">
  <img src="assets/screenshots/route-catalog.png" alt="Catálogo VPNGate con filtros, política de ruta y registro de eventos" width="100%">
  <br><sub>Inventario vivo, procedencia visible, política consciente y memoria de cada transición.</sub>
</p>

## Primeros pasos

Linux es el destino completo porque el aislamiento de VPNGate depende de `SO_BINDTODEVICE` y del enrutamiento por políticas. Direct y Tor también funcionan en Windows.

Para compilar: Rust, Node.js 22+, OpenVPN y Tor.

```bash
git clone https://github.com/tianrking/Vespero.git
cd Vespero
sudo bash scripts/install.sh
```

El instalador compila la consola y el controlador, instala `vespero.service` y genera una contraseña de control dentro del archivo `/etc/default/vespero`, legible únicamente por root.

Conserva privado el plano de control y ábrelo mediante SSH:

```bash
ssh -L 18081:127.0.0.1:18081 root@TU_VPS
```

| Superficie | Valor predeterminado |
| --- | --- |
| Consola web | `http://127.0.0.1:18081` |
| Swagger UI | `http://127.0.0.1:18081/docs` |
| Documento OpenAPI | `http://127.0.0.1:18081/openapi.json` |
| Relay estable | `socks5://127.0.0.1:19080` o `http://127.0.0.1:19080` |
| Servicio | `vespero.service` |
| Configuración | `/etc/default/vespero` |

Nunca expongas a Internet un relay sin autenticación. Si necesitas un control público, mantén Véspero en loopback y termina HTTPS con el proxy inverso que ya administres.

## Coloca Véspero detrás de tu entrada

Tus usuarios siguen conectándose al transporte de siempre. Solo su proxy superior del lado servidor apunta a Véspero.

<details>
<summary><strong>Servidor Hysteria 2</strong></summary>

```yaml
outbounds:
  - name: vespero
    type: socks5
    socks5:
      addr: 127.0.0.1:19080

# El relay de Véspero hoy es TCP. Hysteria conserva QUIC/UDP como transporte.
disableUDP: true
```

</details>

<details>
<summary><strong>Salida de sing-box</strong></summary>

```json
{
  "type": "socks",
  "tag": "vespero",
  "server": "127.0.0.1",
  "server_port": 19080
}
```

</details>

<details>
<summary><strong>Proxy de Mihomo</strong></summary>

```yaml
proxies:
  - name: vespero
    type: socks5
    server: 127.0.0.1
    port: 19080
```

</details>

## Contrólalo desde la web o desde código

Los endpoints protegidos reciben la contraseña como `Authorization: Bearer <password>`. `VESPERO_TOKEN` conserva su nombre interno por compatibilidad; la persona que usa la consola solo ve una contraseña.

```bash
PASSWORD="$(sudo sed -n 's/^VESPERO_TOKEN=//p' /etc/default/vespero)"

# Descubre los proveedores instalados y sus capacidades
curl -H "Authorization: Bearer $PASSWORD" \
  http://127.0.0.1:18081/api/providers

# Da a cada conexión nueva un horizonte Tor alemán
curl -X POST \
  -H "Authorization: Bearer $PASSWORD" \
  -H "Content-Type: application/json" \
  -d '{"provider":"tor","country":"DE"}' \
  http://127.0.0.1:18081/api/egress/select
```

Swagger UI puede autorizar, inspeccionar esquemas y ejecutar todo el plano de control sin instalar otra herramienta.

<p align="center">
  <img src="assets/screenshots/api-console.png" alt="Consola Swagger OpenAPI 3.1 de Véspero" width="100%">
  <br><sub>El mismo plano de control resulta legible para una persona, un script o un agente.</sub>
</p>

## Configuración

Los valores importantes son privados por diseño:

| Variable | Predeterminado | Función |
| --- | --- | --- |
| `VESPERO_CONTROL` | `127.0.0.1:18081` | Listener web y API |
| `VESPERO_RELAY` | `127.0.0.1:19080` | Listener HTTP/SOCKS5 estable |
| `VESPERO_TOKEN` | Generada al instalar | Contraseña de control; nombre compatible |
| `VESPERO_TUN` | `vespero0` | Interfaz OpenVPN de VPNGate |
| `VESPERO_TOR_CMD` | `tor` | Ejecutable de Tor |
| `VESPERO_TOR_SOCKS` | `127.0.0.1:19050` | Puerto SOCKS del Tor administrado |
| `VESPERO_RELAY_USER` / `VESPERO_RELAY_PASS` | Vacío | Autenticación opcional del relay |

Consulta [`packaging/default.env`](packaging/default.env) para ver el conjunto completo. Los valores `VESPERO_*` tienen prioridad; los nombres heredados `VGL_*` continúan disponibles durante la migración.

## Límites sin ambigüedad

- El relay transporta TCP actualmente. Una entrada con UDP debe desactivar ese tráfico o resolverlo fuera de Véspero.
- Elegir un país en Tor limita el circuito; no entrega una IP permanente ni dedicada, y ciertos países pueden carecer de salidas útiles.
- VPNGate es una red viva de voluntarios. Disponibilidad, propiedad, rendimiento y confianza cambian con el tiempo.
- Véspero muestra el tipo de proveedor precisamente porque una salida es una ruta, no una promesa de anonimato.
- Un comportamiento inseguro de la aplicación sigue siendo inseguro bajo cualquier proveedor.

## Construye confianza, no solo binarios

```bash
python3 scripts/check-readmes.py
cargo fmt -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked

cd web
npm ci
npm run build
```

CI repite el trabajo en Ubuntu y Windows, construye paquetes Debian y Windows, los instala en entornos limpios, verifica autenticación y OpenAPI, y solo publica artefactos cuando toda la matriz queda verde.

La prueba Linux de proveedores reales también puede recorrer Direct, Tor, Tor limitado por país, VPNGate y la restauración final a través del mismo relay:

```bash
sudo VESPERO_E2E_FULL=1 ./scripts/e2e-linux.sh
```

Una pasarela Linux ya instalada dispone de una aceptación de versión más estricta y disruptiva. Comprueba la sustitución y cancelación en vivo, la limpieza de procesos/TUN, ambos protocolos del relay y, cuando está configurada, la ruta Hysteria2 completa. Siempre restaura Direct al salir:

```bash
sudo VESPERO_REQUIRE_HYSTERIA=on ./scripts/live-ubuntu-check.sh
```

La arquitectura y las reglas de extensión viven en [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md); los próximos pasos deliberados, en [`docs/ROADMAP.md`](docs/ROADMAP.md).

---

<div align="center">
  <em>Véspero no le pide al cliente que se mueva.<br>Cambia el cielo al otro lado de la conexión.</em>
</div>
