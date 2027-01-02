# britannia-admin

Bot de Discord ligero y determinista para administración y verificación por reacciones. Es un proyecto independiente de `Britannia` y de Lavalink: no usa IA/LLM, OpenRouter, SQLite ni base de datos.

## Stack

- `tokio` (runtime de async)
- `serenity` 0.12 con `rustls_backend` (sin TLS nativo, sin voz, sin cache ni framework estándar)
- `poise` 0.6 (slash commands)
- `dotenvy` (carga de `.env` en local)

Intents del gateway: `GUILDS`, `GUILD_MESSAGES` y `GUILD_MESSAGE_REACTIONS`. Ninguno es privilegiado.

## Comandos

Todos son slash commands `guild_only` y se registran globalmente al arrancar.

| Comando | Permiso requerido | Qué hace |
| --- | --- | --- |
| `/setup_verificacion` | `ADMINISTRATOR` | Publica manualmente el embed amarillo de verificación, reacciona con `BLUE_CHECK_EMOJI` y `RED_CHECK_EMOJI` y guarda el `message_id` en `verify_message_id.txt`. |
| `/kick miembro [motivo]` | `KICK_MEMBERS` | Expulsa al miembro con motivo opcional (máximo 512 caracteres). Responde de forma efímera. |
| `/clear cantidad` | `MANAGE_MESSAGES` | Borra entre 1 y 100 mensajes del canal actual y responde de forma efímera. |

`/clear` usa el borrado en bloque de Discord cuando puede. Si hay mensajes de más de 14 días (Discord no permite borrarlos en bloque), reintenta borrarlos uno a uno.

## Verificación por reacciones

`/setup_verificacion` publica un embed con borde `0xFFD000` y el siguiente texto (con los valores configurados):

```text
***Si eres*** **ciudadano** ***de Britannia, reacciona al*** <a:Britannico:1588704745185607850> ***para obtener el rol de***
<@&1434566418677895299>

***Si eres de otra ciudad, reacciona al*** <a:Extranjero:1588704618605580298> ***para obtener el rol de***
<@&1436854152658554963>
```

El embed no tiene título; solo muestra la descripción anterior con color amarillo `0xFFD000`.

El bot reacciona al mensaje con ambos emojis. El `message_id` se guarda en `verify_message_id.txt` (en el directorio de trabajo) y se recarga al iniciar si el archivo existe, sin SQLite.

Al arrancar, en el evento `Ready`, el bot comprueba `VERIFY_CHANNEL_ID`:

- Si no hay `message_id` guardado, o el mensaje guardado ya no existe en ese canal, publica automáticamente el panel con las dos reacciones y guarda el nuevo ID.
- Si el mensaje guardado sigue existiendo en ese canal, no publica otro.
- Si no puede comprobar el mensaje por un error distinto de «mensaje desconocido» (por ejemplo, permisos), no publica nada para evitar duplicados y lo registra en el log.

Comportamiento de las reacciones:

- Reacción `BLUE_CHECK_EMOJI`: asigna `CITIZEN_ROLE_ID`, quita `FOREIGNER_ROLE_ID` y elimina la reacción `RED_CHECK_EMOJI` de ese usuario.
- Reacción `RED_CHECK_EMOJI`: asigna `FOREIGNER_ROLE_ID`, quita `CITIZEN_ROLE_ID` y elimina la reacción `BLUE_CHECK_EMOJI` de ese usuario.
- Al quitar una reacción: se quita el rol correspondiente.
- Se ignoran las reacciones del propio bot, las de otros mensajes y los emojis no configurados.
- `BLUE_CHECK_EMOJI` y `RED_CHECK_EMOJI` admiten emojis Unicode (`✅`, `✔️`) o personalizados (`<:nombre:id>` / `<a:nombre:id>`). En los personalizados se compara por ID, así que el nombre o la animación pueden cambiar sin tocar código.

Eliminar la reacción opuesta de otro usuario requiere el permiso **Gestionar mensajes** (`Manage Messages`), además de **Gestionar roles** para los roles. Si publicas un panel nuevo con `/setup_verificacion`, el archivo y la memoria se actualizan al mensaje nuevo y las reacciones del panel anterior dejan de procesarse.

## Requisitos en Discord

- Un bot creado en el [Discord Developer Portal](https://discord.com/developers/applications) con el token en `DISCORD_TOKEN`.
- El ID numérico del canal donde se publica el panel en `VERIFY_CHANNEL_ID`.
- Los IDs numéricos de los roles de ciudadano y extranjero en `CITIZEN_ROLE_ID` y `FOREIGNER_ROLE_ID`.
- Invita al bot con los scopes `bot` y `applications.commands` y estos permisos:
  - `Manage Roles` (Gestionar roles)
  - `Kick Members` (Expulsar miembros)
  - `Manage Messages` (Gestionar mensajes)
  - `Read Message History` (Leer historial de mensajes)
  - `Send Messages` (Enviar mensajes)
  - `Embed Links` (Insertar enlaces)
  - `Add Reactions` (Añadir reacciones)
  - `View Channels` (Ver canales)

  URL de ejemplo con esos permisos (sustituye `TU_APP_ID`):

  ```text
  https://discord.com/oauth2/authorize?client_id=TU_APP_ID&permissions=268528706&scope=bot%20applications.commands
  ```

- **Jerarquía de roles:** el rol más alto del bot debe estar por encima de `CITIZEN_ROLE_ID` y `FOREIGNER_ROLE_ID` para poder asignarlos y quitarlos. Para `/kick`, también debe estar por encima del rol más alto del miembro expulsado.
- **Canal de verificación:** el bot debe poder ver `VERIFY_CHANNEL_ID`, enviar mensajes con embeds, leer su historial, añadir reacciones y gestionar mensajes (para quitar la reacción opuesta).
- En el portal no hace falta activar ningún intent privilegiado (ni `MESSAGE_CONTENT`, ni `GUILD_MEMBERS`).

## Configuración

Copia `.env.example` a `.env`, rellena el token y sustituye `VERIFY_CHANNEL_ID` por el ID real del canal. Los valores de prueba de roles y emojis ya están incluidos:

```dotenv
DISCORD_TOKEN=tu_token_del_bot
VERIFY_CHANNEL_ID=123456789012345678
CITIZEN_ROLE_ID=1434566418677895299
FOREIGNER_ROLE_ID=1436854152658554963
BLUE_CHECK_EMOJI=<a:Britannico:1588704745185607850>
RED_CHECK_EMOJI=<a:Extranjero:1588704618605580298>
```

Todos los IDs deben ser IDs numéricos de Discord (snowflakes), no nombres. `CITIZEN_ROLE_ID` y `FOREIGNER_ROLE_ID` deben ser distintos, y los dos emojis también. No subas `.env` al repositorio.

## Probar en local

Necesitas una toolchain de Rust estable reciente (las versiones bloqueadas en `Cargo.lock` requieren Rust 1.89 o superior).

```bash
cargo run
```

La primera vez que arranca registra los comandos globalmente y publica el panel en `VERIFY_CHANNEL_ID` si todavía no hay un mensaje guardado. Discord puede tardar hasta una hora en mostrar los comandos en todos los servidores; si acabas de registrar el bot, espera o vuelve a abrir el cliente. `/setup_verificacion` sigue disponible para publicar o reemplazar el panel manualmente.

## Compilar para el VPS sin compilar en el VPS

El VPS de destino es `163.176.67.65` (Linux x86_64). Genera el binario en tu máquina y súbelo ya compilado. Para evitar problemas de glibc, se recomienda un binario estático con el target `x86_64-unknown-linux-musl`.

### Opción A: Docker en tu máquina (Windows, macOS o Linux)

Desde la carpeta `britannia-admin`:

```powershell
docker run --rm -v "${PWD}:/src" -w /src rust:1-slim-bookworm bash -lc "apt-get update && apt-get install -y musl-tools && rustup target add x86_64-unknown-linux-musl && cargo build --release --locked --target x86_64-unknown-linux-musl"
```

En Linux/macOS cambia `"${PWD}:/src"` por `"$(pwd):/src"`.

### Opción B: WSL2 o una máquina Linux

```bash
sudo apt-get update && sudo apt-get install -y musl-tools
rustup target add x86_64-unknown-linux-musl
cargo build --release --locked --target x86_64-unknown-linux-musl
```

El binario queda en `target/x86_64-unknown-linux-musl/release/britannia-admin`. Si el VPS no fuera x86_64, usa el target correspondiente (por ejemplo `aarch64-unknown-linux-musl`).

## Despliegue en `163.176.67.65`

Sube el binario y la unidad systemd:

```powershell
scp target/x86_64-unknown-linux-musl/release/britannia-admin root@163.176.67.65:/tmp/britannia-admin
scp britannia-admin.service root@163.176.67.65:/tmp/britannia-admin.service
```

Entra por SSH y prepara el servicio (solo la primera vez):

```bash
ssh root@163.176.67.65

useradd --system --user-group --home-dir /opt/britannia-admin --shell /usr/sbin/nologin britannia-admin

install -d -o britannia-admin -g britannia-admin -m 0750 /opt/britannia-admin
install -o britannia-admin -g britannia-admin -m 0750 /tmp/britannia-admin /opt/britannia-admin/britannia-admin
install -o root -g root -m 0644 /tmp/britannia-admin.service /etc/systemd/system/britannia-admin.service

# Crea el .env directamente en el VPS para evitar finales de línea CRLF.
install -o britannia-admin -g britannia-admin -m 0600 /dev/null /opt/britannia-admin/.env
nano /opt/britannia-admin/.env

systemctl daemon-reload
systemctl enable --now britannia-admin
systemctl status britannia-admin --no-pager
journalctl -u britannia-admin -f
```

Contenido esperado de `/opt/britannia-admin/.env`:

```dotenv
DISCORD_TOKEN=tu_token_del_bot
VERIFY_CHANNEL_ID=ID_REAL_DEL_CANAL
CITIZEN_ROLE_ID=1434566418677895299
FOREIGNER_ROLE_ID=1436854152658554963
BLUE_CHECK_EMOJI=<a:Britannico:1588704745185607850>
RED_CHECK_EMOJI=<a:Extranjero:1588704618605580298>
```

Al actualizar desde la versión anterior, sustituye el binario y la unidad systemd, añade `VERIFY_CHANNEL_ID` al `.env` del VPS con el ID real del canal y reinicia el servicio. El panel se publicará automáticamente al arrancar si no hay un mensaje guardado válido en ese canal; también puedes ejecutar `/setup_verificacion` manualmente.

Para actualizar el binario más adelante:

```bash
systemctl stop britannia-admin
install -o britannia-admin -g britannia-admin -m 0750 /tmp/britannia-admin /opt/britannia-admin/britannia-admin
systemctl start britannia-admin
```

El servicio lee `.env` con `EnvironmentFile`; `dotenvy` solo se usa como comodín si ejecutas el binario manualmente desde `/opt/britannia-admin`. La unidad incluye endurecimiento básico (`ProtectSystem=strict`, `PrivateTmp`, `NoNewPrivileges`, sin capabilities) y `ReadWritePaths=/opt/britannia-admin` para que el servicio pueda crear y actualizar `verify_message_id.txt`. También reinicia automáticamente con `Restart=on-failure`.

## Variables y archivos

```text
britannia-admin/
├── Cargo.toml
├── Cargo.lock
├── src/main.rs
├── .env.example
├── .gitignore
├── .gitattributes
├── britannia-admin.service
├── verify_message_id.txt   (generado al publicar el panel, ignorado por Git)
└── README.md
```
