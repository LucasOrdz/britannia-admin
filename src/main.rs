use std::{env, fs, sync::RwLock};

use poise::serenity_prelude as serenity;

type Error = Box<dyn std::error::Error + Send + Sync>;
type Context<'a> = poise::Context<'a, Data, Error>;

const VERIFY_MESSAGE_FILE: &str = "verify_message_id.txt";
const ROLE_ADD_AUDIT_REASON: &str = "Rol de verificación asignado por reacción";
const ROLE_REMOVE_AUDIT_REASON: &str = "Rol de verificación retirado por reacción";
const MAX_AUDIT_REASON_CHARS: usize = 512;
const CLEAR_MIN: u8 = 1;
const CLEAR_MAX: u8 = 100;

// Códigos de error JSON de Discord.
const MISSING_PERMISSIONS_ERROR: isize = 50013;
const UNKNOWN_MESSAGE_ERROR: isize = 10008;
const OLD_MESSAGE_BULK_DELETE_ERROR: isize = 50034;

struct Data {
    bot_user_id: serenity::UserId,
    verify_channel_id: serenity::ChannelId,
    citizen_role_id: serenity::RoleId,
    foreigner_role_id: serenity::RoleId,
    blue_emoji: serenity::ReactionType,
    red_emoji: serenity::ReactionType,
    verify_message_id: RwLock<Option<serenity::MessageId>>,
}

struct Config {
    token: String,
    verify_channel_id: serenity::ChannelId,
    citizen_role_id: serenity::RoleId,
    foreigner_role_id: serenity::RoleId,
    blue_emoji: serenity::ReactionType,
    red_emoji: serenity::ReactionType,
}

impl Config {
    fn from_env() -> Result<Self, String> {
        let token = required_env("DISCORD_TOKEN")?;
        if token.is_empty() {
            return Err("DISCORD_TOKEN está vacío.".to_owned());
        }

        let verify_channel_id =
            parse_channel_id("VERIFY_CHANNEL_ID", &required_env("VERIFY_CHANNEL_ID")?)?;
        let citizen_role_id = parse_role_id("CITIZEN_ROLE_ID", &required_env("CITIZEN_ROLE_ID")?)?;
        let foreigner_role_id =
            parse_role_id("FOREIGNER_ROLE_ID", &required_env("FOREIGNER_ROLE_ID")?)?;
        if citizen_role_id == foreigner_role_id {
            return Err(
                "CITIZEN_ROLE_ID y FOREIGNER_ROLE_ID deben ser roles distintos.".to_owned(),
            );
        }

        let blue_emoji = parse_emoji("BLUE_CHECK_EMOJI", &required_env("BLUE_CHECK_EMOJI")?)?;
        let red_emoji = parse_emoji("RED_CHECK_EMOJI", &required_env("RED_CHECK_EMOJI")?)?;
        if emoji_matches(&blue_emoji, &red_emoji) {
            return Err(
                "BLUE_CHECK_EMOJI y RED_CHECK_EMOJI deben ser emojis distintos.".to_owned(),
            );
        }

        Ok(Self {
            token,
            verify_channel_id,
            citizen_role_id,
            foreigner_role_id,
            blue_emoji,
            red_emoji,
        })
    }
}

fn required_env(name: &str) -> Result<String, String> {
    env::var(name)
        .map(|value| value.trim().to_owned())
        .map_err(|_| format!("Falta la variable de entorno {name}."))
}

fn parse_role_id(name: &str, raw: &str) -> Result<serenity::RoleId, String> {
    parse_nonzero_id(name, raw).map(serenity::RoleId::new)
}

fn parse_channel_id(name: &str, raw: &str) -> Result<serenity::ChannelId, String> {
    parse_nonzero_id(name, raw).map(serenity::ChannelId::new)
}

fn parse_nonzero_id(name: &str, raw: &str) -> Result<u64, String> {
    if raw.is_empty() {
        return Err(format!("{name} está vacío."));
    }

    let id = raw
        .parse::<u64>()
        .map_err(|_| format!("{name} debe ser un ID numérico de Discord."))?;
    if id == 0 {
        return Err(format!("{name} no puede ser 0."));
    }

    Ok(id)
}

fn parse_emoji(name: &str, raw: &str) -> Result<serenity::ReactionType, String> {
    if raw.is_empty() {
        return Err(format!("{name} está vacío."));
    }

    serenity::ReactionType::try_from(raw).map_err(|_| {
        format!(
            "{name} debe ser un emoji Unicode o personalizado con formato <:nombre:id> o <a:nombre:id>."
        )
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VerificationRole {
    Citizen,
    Foreigner,
}

impl VerificationRole {
    fn role_id(self, data: &Data) -> serenity::RoleId {
        match self {
            Self::Citizen => data.citizen_role_id,
            Self::Foreigner => data.foreigner_role_id,
        }
    }

    fn opposite_role_id(self, data: &Data) -> serenity::RoleId {
        match self {
            Self::Citizen => data.foreigner_role_id,
            Self::Foreigner => data.citizen_role_id,
        }
    }

    fn opposite_emoji(self, data: &Data) -> &serenity::ReactionType {
        match self {
            Self::Citizen => &data.red_emoji,
            Self::Foreigner => &data.blue_emoji,
        }
    }
}

#[tokio::main]
async fn main() {
    if let Err(error) = run().await {
        eprintln!("[britannia-admin] Error fatal: {error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Error> {
    // En systemd las variables llegan por EnvironmentFile; en local, por .env.
    dotenvy::dotenv().ok();

    let Config {
        token,
        verify_channel_id,
        citizen_role_id,
        foreigner_role_id,
        blue_emoji,
        red_emoji,
    } = Config::from_env()?;

    let framework = poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: vec![setup_verificacion(), kick(), clear()],
            event_handler: |ctx, event, framework, data| {
                Box::pin(event_handler(ctx, event, framework, data))
            },
            on_error: |error| Box::pin(on_error(error)),
            ..Default::default()
        })
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                poise::builtins::register_globally(ctx, &framework.options().commands).await?;
                println!(
                    "[britannia-admin] Conectado como {} ({}). {} comandos registrados globalmente.",
                    ready.user.name,
                    ready.user.id,
                    framework.options().commands.len()
                );

                let verify_message_id = load_verify_message_id();
                if let Some(message_id) = verify_message_id {
                    println!(
                        "[britannia-admin] Mensaje de verificación cargado desde {VERIFY_MESSAGE_FILE}: {message_id}."
                    );
                }

                Ok(Data {
                    bot_user_id: ready.user.id,
                    verify_channel_id,
                    citizen_role_id,
                    foreigner_role_id,
                    blue_emoji,
                    red_emoji,
                    verify_message_id: RwLock::new(verify_message_id),
                })
            })
        })
        .build();

    // El bot consume interacciones y reacciones del mensaje de verificación.
    // Ninguno de estos intents es privilegiado.
    let intents = serenity::GatewayIntents::GUILDS
        | serenity::GatewayIntents::GUILD_MESSAGES
        | serenity::GatewayIntents::GUILD_MESSAGE_REACTIONS;
    let mut client = serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await?;

    println!("[britannia-admin] Iniciando conexión con Discord...");
    client.start().await?;

    Ok(())
}

/// Envía el panel público de verificación por reacciones.
#[poise::command(
    slash_command,
    guild_only,
    default_member_permissions = "ADMINISTRATOR",
    required_permissions = "ADMINISTRATOR",
    required_bot_permissions = "MANAGE_ROLES | MANAGE_MESSAGES | SEND_MESSAGES | EMBED_LINKS | ADD_REACTIONS | READ_MESSAGE_HISTORY"
)]
async fn setup_verificacion(ctx: Context<'_>) -> Result<(), Error> {
    let data = ctx.data();

    // Se reconoce el comando antes de publicar y reaccionar para evitar el límite de 3 segundos.
    ctx.defer().await?;
    let reply = ctx
        .send(poise::CreateReply::default().embed(verification_embed(data)))
        .await?;
    let message = reply.message().await?;

    configure_verification_message(ctx.http(), message.channel_id, message.id, data).await?;

    Ok(())
}

fn verification_embed(data: &Data) -> serenity::CreateEmbed {
    serenity::CreateEmbed::new()
        .description(verification_description(
            &data.blue_emoji,
            data.citizen_role_id,
            &data.red_emoji,
            data.foreigner_role_id,
        ))
        .color(0xFFD000)
}

fn verification_description(
    blue_emoji: &serenity::ReactionType,
    citizen_role_id: serenity::RoleId,
    red_emoji: &serenity::ReactionType,
    foreigner_role_id: serenity::RoleId,
) -> String {
    format!(
        "***Si eres*** **ciudadano** ***de Britannia, reacciona al*** {blue_emoji} ***para obtener el rol de***\n<@&{citizen_role_id}>\n\n***Si eres de otra ciudad, reacciona al*** {red_emoji} ***para obtener el rol de***\n<@&{foreigner_role_id}>"
    )
}

/// Publica el panel en un canal, guarda su ID y añade las dos reacciones.
async fn publish_verification_panel(
    http: &serenity::Http,
    channel_id: serenity::ChannelId,
    data: &Data,
) -> Result<serenity::MessageId, Error> {
    let message = channel_id
        .send_message(
            http,
            serenity::CreateMessage::new().embed(verification_embed(data)),
        )
        .await?;

    configure_verification_message(http, channel_id, message.id, data).await?;
    Ok(message.id)
}

async fn configure_verification_message(
    http: &serenity::Http,
    channel_id: serenity::ChannelId,
    message_id: serenity::MessageId,
    data: &Data,
) -> Result<(), Error> {
    save_verify_message_id(message_id)?;
    *data
        .verify_message_id
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(message_id);

    http.create_reaction(channel_id, message_id, &data.blue_emoji)
        .await?;
    http.create_reaction(channel_id, message_id, &data.red_emoji)
        .await?;

    println!(
        "[britannia-admin] Panel de verificación publicado en el canal {channel_id} (mensaje {message_id})."
    );

    Ok(())
}

fn load_verify_message_id() -> Option<serenity::MessageId> {
    let contents = match fs::read_to_string(VERIFY_MESSAGE_FILE) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            eprintln!("[britannia-admin] No se pudo leer {VERIFY_MESSAGE_FILE}: {error}");
            return None;
        }
    };

    match contents.trim().parse::<u64>() {
        Ok(message_id) if message_id != 0 => Some(serenity::MessageId::new(message_id)),
        _ => {
            eprintln!(
                "[britannia-admin] {VERIFY_MESSAGE_FILE} no contiene un ID de mensaje válido."
            );
            None
        }
    }
}

fn save_verify_message_id(message_id: serenity::MessageId) -> std::io::Result<()> {
    fs::write(VERIFY_MESSAGE_FILE, format!("{}\n", message_id.get()))
}

/// Expulsa a un miembro del servidor, opcionalmente con un motivo.
#[poise::command(
    slash_command,
    guild_only,
    ephemeral,
    default_member_permissions = "KICK_MEMBERS",
    required_permissions = "KICK_MEMBERS",
    required_bot_permissions = "KICK_MEMBERS"
)]
async fn kick(
    ctx: Context<'_>,
    #[description = "Miembro a expulsar"] miembro: serenity::Member,
    #[description = "Motivo de la expulsión (opcional)"] motivo: Option<String>,
) -> Result<(), Error> {
    let Some(guild_id) = ctx.guild_id() else {
        ctx.send(
            poise::CreateReply::default()
                .content("Este comando solo se puede usar en un servidor.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    };

    let reason = motivo
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());

    if let Some(reason) = reason {
        if reason.chars().count() > MAX_AUDIT_REASON_CHARS {
            ctx.send(
                poise::CreateReply::default()
                    .content(format!(
                        "El motivo no puede superar los {MAX_AUDIT_REASON_CHARS} caracteres."
                    ))
                    .ephemeral(true),
            )
            .await?;
            return Ok(());
        }
    }

    if miembro.user.id == ctx.framework().bot_id {
        ctx.send(
            poise::CreateReply::default()
                .content("No puedo expulsarme a mí mismo.")
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    ctx.defer_ephemeral().await?;

    let result = match reason {
        Some(reason) => {
            guild_id
                .kick_with_reason(ctx.http(), miembro.user.id, reason)
                .await
        }
        None => guild_id.kick(ctx.http(), miembro.user.id).await,
    };

    let display_name = miembro.display_name();

    match result {
        Ok(()) => {
            let message = match reason {
                Some(reason) => format!("Se expulsó a **{display_name}**. Motivo: {reason}"),
                None => format!("Se expulsó a **{display_name}**."),
            };
            ctx.say(message).await?;
        }
        Err(error) => {
            eprintln!(
                "[britannia-admin] No se pudo expulsar a {} ({}) de {}: {error}",
                display_name, miembro.user.id, guild_id
            );
            ctx.say(kick_error_message(&error)).await?;
        }
    }

    Ok(())
}

/// Borra entre 1 y 100 mensajes recientes del canal actual.
#[poise::command(
    slash_command,
    guild_only,
    ephemeral,
    default_member_permissions = "MANAGE_MESSAGES",
    required_permissions = "MANAGE_MESSAGES",
    required_bot_permissions = "MANAGE_MESSAGES | READ_MESSAGE_HISTORY"
)]
async fn clear(
    ctx: Context<'_>,
    #[description = "Cantidad de mensajes a borrar (1-100)"]
    #[min = 1]
    #[max = 100]
    cantidad: u8,
) -> Result<(), Error> {
    if !(CLEAR_MIN..=CLEAR_MAX).contains(&cantidad) {
        ctx.send(
            poise::CreateReply::default()
                .content(format!(
                    "La cantidad debe estar entre {CLEAR_MIN} y {CLEAR_MAX}."
                ))
                .ephemeral(true),
        )
        .await?;
        return Ok(());
    }

    ctx.defer_ephemeral().await?;

    match delete_latest_messages(ctx.http(), ctx.channel_id(), cantidad).await {
        Ok(0) => {
            ctx.say("No hay mensajes para borrar en este canal.")
                .await?;
        }
        Ok(1) => {
            ctx.say("Se borró 1 mensaje.").await?;
        }
        Ok(deleted) => {
            ctx.say(format!("Se borraron {deleted} mensajes.")).await?;
        }
        Err(error) => {
            eprintln!(
                "[britannia-admin] No se pudieron borrar mensajes en {}: {error}",
                ctx.channel_id()
            );
            ctx.say(clear_error_message(&error)).await?;
        }
    }

    Ok(())
}

/// Borra los últimos `cantidad` mensajes del canal.
///
/// Discord solo permite borrar en bloque mensajes de menos de 14 días, así que
/// si el borrado en bloque falla por ese motivo (o porque un mensaje ya no
/// existe), se reintenta mensaje por mensaje.
async fn delete_latest_messages(
    http: &serenity::Http,
    channel_id: serenity::ChannelId,
    cantidad: u8,
) -> Result<usize, serenity::Error> {
    let messages = channel_id
        .messages(http, serenity::GetMessages::new().limit(cantidad))
        .await?;

    let ids: Vec<serenity::MessageId> = messages.into_iter().map(|message| message.id).collect();
    if ids.is_empty() {
        return Ok(0);
    }

    let total = ids.len();

    match channel_id.delete_messages(http, ids.iter().copied()).await {
        Ok(()) => Ok(total),
        Err(error) if needs_individual_delete(&error) => {
            let mut deleted = 0;

            for id in ids {
                match channel_id.delete_message(http, id).await {
                    Ok(()) => deleted += 1,
                    Err(error) if discord_error_code(&error) == Some(UNKNOWN_MESSAGE_ERROR) => {}
                    Err(error) => return Err(error),
                }
            }

            Ok(deleted)
        }
        Err(error) => Err(error),
    }
}

async fn event_handler(
    ctx: &serenity::Context,
    event: &serenity::FullEvent,
    _framework: poise::FrameworkContext<'_, Data, Error>,
    data: &Data,
) -> Result<(), Error> {
    match event {
        serenity::FullEvent::Ready { .. } => {
            handle_ready(ctx, data).await?;
        }
        serenity::FullEvent::ReactionAdd { add_reaction } => {
            handle_reaction_add(ctx, data, add_reaction).await?;
        }
        serenity::FullEvent::ReactionRemove { removed_reaction } => {
            handle_reaction_remove(ctx, data, removed_reaction).await?;
        }
        _ => {}
    }

    Ok(())
}

/// Recupera o publica el panel al arrancar sin duplicar mensajes existentes.
async fn handle_ready(ctx: &serenity::Context, data: &Data) -> Result<(), Error> {
    let channel_id = data.verify_channel_id;

    // Si el archivo ya contiene un ID válido, se usa directamente sin tocar el canal.
    if let Some(message_id) = load_verify_message_id() {
        *data
            .verify_message_id
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(message_id);
        println!(
            "[britannia-admin] El panel de verificación existente se conserva en el canal {channel_id} (mensaje {message_id})."
        );
        return Ok(());
    }

    // Sin archivo: se busca un panel previo del bot en los últimos 50 mensajes.
    match find_existing_verification_message(ctx, data).await {
        Ok(Some(message_id)) => {
            save_verify_message_id(message_id)?;
            *data
                .verify_message_id
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(message_id);
            println!(
                "[britannia-admin] Panel de verificación existente encontrado en el canal {channel_id} (mensaje {message_id}); no se publica otro."
            );
            return Ok(());
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!(
                "[britannia-admin] No se pudo buscar un panel de verificación previo en el canal {channel_id}: {error}. No se publicará otro para evitar duplicados."
            );
            return Ok(());
        }
    }

    // Solo aquí no había archivo ni un panel previo del bot en el canal.
    let message_id = publish_verification_panel(&ctx.http, channel_id, data).await?;
    println!(
        "[britannia-admin] Panel de verificación publicado automáticamente en el canal {channel_id} (mensaje {message_id})."
    );

    Ok(())
}

async fn find_existing_verification_message(
    ctx: &serenity::Context,
    data: &Data,
) -> Result<Option<serenity::MessageId>, Error> {
    let messages = data
        .verify_channel_id
        .messages(&ctx.http, serenity::GetMessages::new().limit(50))
        .await?;

    Ok(messages
        .into_iter()
        .find(|message| is_verification_panel_message(data, message))
        .map(|message| message.id))
}

fn is_verification_panel_message(data: &Data, message: &serenity::Message) -> bool {
    if message.author.id != data.bot_user_id {
        return false;
    }

    let expected_description = verification_description(
        &data.blue_emoji,
        data.citizen_role_id,
        &data.red_emoji,
        data.foreigner_role_id,
    );

    message.embeds.iter().any(|embed| {
        embed.colour == Some(serenity::Colour::new(0xFFD000))
            && (embed.description.as_deref() == Some(expected_description.as_str())
                || embed.title.as_deref() == Some("Verificación"))
    })
}

async fn handle_reaction_add(
    ctx: &serenity::Context,
    data: &Data,
    reaction: &serenity::Reaction,
) -> Result<(), Error> {
    let Some((guild_id, user_id)) = tracked_reaction_target(data, reaction) else {
        return Ok(());
    };
    let Some(role) = verification_role_for_emoji(data, &reaction.emoji) else {
        return Ok(());
    };

    let role_to_add = role.role_id(data);
    let role_to_remove = role.opposite_role_id(data);
    let opposite_emoji = role.opposite_emoji(data);

    let role_assigned = match ctx
        .http
        .add_member_role(guild_id, user_id, role_to_add, Some(ROLE_ADD_AUDIT_REASON))
        .await
    {
        Ok(()) => true,
        Err(error) => {
            log_reaction_role_error("asignar", guild_id, user_id, role_to_add, &error);
            false
        }
    };

    if role_assigned {
        if let Err(error) = ctx
            .http
            .remove_member_role(
                guild_id,
                user_id,
                role_to_remove,
                Some(ROLE_REMOVE_AUDIT_REASON),
            )
            .await
        {
            log_reaction_role_error("quitar", guild_id, user_id, role_to_remove, &error);
        }
    }

    // Se elimina la reacción opuesta del usuario para que no queden ambas marcadas.
    if let Err(error) = ctx
        .http
        .delete_reaction(
            reaction.channel_id,
            reaction.message_id,
            user_id,
            opposite_emoji,
        )
        .await
    {
        eprintln!(
            "[britannia-admin] No se pudo quitar la reacción opuesta a {user_id} en el mensaje {}: {error}",
            reaction.message_id
        );
        if discord_error_code(&error) == Some(MISSING_PERMISSIONS_ERROR) {
            eprintln!(
                "[britannia-admin] Revisa el permiso Gestionar mensajes para poder quitar reacciones de otros usuarios."
            );
        }
    }

    Ok(())
}

async fn handle_reaction_remove(
    ctx: &serenity::Context,
    data: &Data,
    reaction: &serenity::Reaction,
) -> Result<(), Error> {
    let Some((guild_id, user_id)) = tracked_reaction_target(data, reaction) else {
        return Ok(());
    };
    let Some(role) = verification_role_for_emoji(data, &reaction.emoji) else {
        return Ok(());
    };

    let role_id = role.role_id(data);
    if let Err(error) = ctx
        .http
        .remove_member_role(guild_id, user_id, role_id, Some(ROLE_REMOVE_AUDIT_REASON))
        .await
    {
        log_reaction_role_error("quitar", guild_id, user_id, role_id, &error);
    }

    Ok(())
}

/// Devuelve `(guild, usuario)` solo si la reacción es de otro usuario sobre el panel guardado.
fn tracked_reaction_target(
    data: &Data,
    reaction: &serenity::Reaction,
) -> Option<(serenity::GuildId, serenity::UserId)> {
    let user_id = reaction.user_id?;
    if user_id == data.bot_user_id || !is_verification_message(data, reaction.message_id) {
        return None;
    }

    Some((reaction.guild_id?, user_id))
}

fn is_verification_message(data: &Data, message_id: serenity::MessageId) -> bool {
    data.verify_message_id
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some_and(|stored| stored == message_id)
}

fn verification_role_for_emoji(
    data: &Data,
    emoji: &serenity::ReactionType,
) -> Option<VerificationRole> {
    if emoji_matches(&data.blue_emoji, emoji) {
        Some(VerificationRole::Citizen)
    } else if emoji_matches(&data.red_emoji, emoji) {
        Some(VerificationRole::Foreigner)
    } else {
        None
    }
}

/// Compara emojis ignorando el selector de variación Unicode y el nombre de los personalizados.
fn emoji_matches(configured: &serenity::ReactionType, actual: &serenity::ReactionType) -> bool {
    match (configured, actual) {
        (
            serenity::ReactionType::Custom { id: configured, .. },
            serenity::ReactionType::Custom { id: actual, .. },
        ) => configured == actual,
        (serenity::ReactionType::Unicode(configured), serenity::ReactionType::Unicode(actual)) => {
            normalize_unicode_emoji(configured) == normalize_unicode_emoji(actual)
        }
        _ => false,
    }
}

fn normalize_unicode_emoji(emoji: &str) -> String {
    emoji
        .chars()
        .filter(|character| !matches!(character, '\u{FE0E}' | '\u{FE0F}'))
        .collect()
}

fn log_reaction_role_error(
    action: &str,
    guild_id: serenity::GuildId,
    user_id: serenity::UserId,
    role_id: serenity::RoleId,
    error: &serenity::Error,
) {
    eprintln!(
        "[britannia-admin] No se pudo {action} el rol {role_id} a {user_id} en {guild_id}: {error}"
    );
    if discord_error_code(error) == Some(MISSING_PERMISSIONS_ERROR) {
        eprintln!(
            "[britannia-admin] Revisa el permiso Gestionar roles y que el rol del bot esté por encima de {role_id}."
        );
    }
}

fn discord_error_code(error: &serenity::Error) -> Option<isize> {
    match error {
        serenity::Error::Http(serenity::HttpError::UnsuccessfulRequest(response)) => {
            Some(response.error.code)
        }
        _ => None,
    }
}

fn needs_individual_delete(error: &serenity::Error) -> bool {
    matches!(
        discord_error_code(error),
        Some(OLD_MESSAGE_BULK_DELETE_ERROR) | Some(UNKNOWN_MESSAGE_ERROR)
    )
}

fn kick_error_message(error: &serenity::Error) -> &'static str {
    if discord_error_code(error) == Some(MISSING_PERMISSIONS_ERROR) {
        "No pude expulsar al miembro: mi rol está por debajo del suyo o no tengo el permiso **Expulsar miembros**."
    } else {
        "No pude expulsar al miembro. Revisa mis permisos y la jerarquía de roles."
    }
}

fn clear_error_message(error: &serenity::Error) -> &'static str {
    if discord_error_code(error) == Some(MISSING_PERMISSIONS_ERROR) {
        "No pude borrar los mensajes: me falta el permiso **Gestionar mensajes** o acceso a este canal."
    } else {
        "No pude borrar los mensajes. Revisa mis permisos en este canal e inténtalo de nuevo."
    }
}

async fn on_error(error: poise::FrameworkError<'_, Data, Error>) {
    match error {
        poise::FrameworkError::Setup { error, .. } => {
            eprintln!("[britannia-admin] Error en la configuración inicial: {error}");
            // Sin datos inicializados poise no puede despachar eventos; se deja
            // que systemd reinicie el servicio.
            std::process::exit(1);
        }
        poise::FrameworkError::EventHandler { error, event, .. } => {
            eprintln!(
                "[britannia-admin] Error en el evento {}: {error}",
                event.snake_case_name()
            );
        }
        poise::FrameworkError::Command { error, ctx, .. } => {
            eprintln!(
                "[britannia-admin] Error en el comando /{}: {error}",
                ctx.command().name
            );
            let _ = ctx
                .send(
                    poise::CreateReply::default()
                        .content("Ocurrió un error al ejecutar el comando. Inténtalo de nuevo.")
                        .ephemeral(true),
                )
                .await;
        }
        poise::FrameworkError::MissingUserPermissions {
            ctx,
            missing_permissions,
            ..
        } => {
            let detalle = missing_permissions
                .map(|permissions| format!(" Faltan: {permissions}."))
                .unwrap_or_default();
            let message =
                format!("No tienes permisos suficientes para usar este comando.{detalle}");
            let _ = ctx
                .send(
                    poise::CreateReply::default()
                        .content(message)
                        .ephemeral(true),
                )
                .await;
        }
        poise::FrameworkError::MissingBotPermissions {
            ctx,
            missing_permissions,
            ..
        } => {
            let message = format!(
                "No puedo ejecutar este comando porque me faltan permisos: {missing_permissions}."
            );
            let _ = ctx
                .send(
                    poise::CreateReply::default()
                        .content(message)
                        .ephemeral(true),
                )
                .await;
        }
        poise::FrameworkError::GuildOnly { ctx, .. } => {
            let _ = ctx
                .send(
                    poise::CreateReply::default()
                        .content("Este comando solo se puede usar en un servidor.")
                        .ephemeral(true),
                )
                .await;
        }
        other => {
            if let Err(error) = poise::builtins::on_error(other).await {
                eprintln!("[britannia-admin] Error al manejar un error del framework: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_slash_only(command: &poise::Command<Data, Error>) {
        assert!(command.slash_action.is_some());
        assert!(command.prefix_action.is_none());
        assert!(command.guild_only);
    }

    #[test]
    fn setup_verificacion_es_solo_para_administradores() {
        let command = setup_verificacion();

        assert_slash_only(&command);
        assert_eq!(command.name, "setup_verificacion");
        assert!(!command.ephemeral);
        assert_eq!(
            command.default_member_permissions,
            serenity::Permissions::ADMINISTRATOR
        );
        assert_eq!(
            command.required_permissions,
            serenity::Permissions::ADMINISTRATOR
        );
        assert!(command.required_bot_permissions.contains(
            serenity::Permissions::MANAGE_ROLES
                | serenity::Permissions::MANAGE_MESSAGES
                | serenity::Permissions::ADD_REACTIONS
                | serenity::Permissions::READ_MESSAGE_HISTORY
        ));
    }

    #[test]
    fn kick_requiere_kick_members_y_responde_efimero() {
        let command = kick();

        assert_slash_only(&command);
        assert_eq!(command.name, "kick");
        assert!(command.ephemeral);
        assert_eq!(
            command.default_member_permissions,
            serenity::Permissions::KICK_MEMBERS
        );
        assert_eq!(
            command.required_permissions,
            serenity::Permissions::KICK_MEMBERS
        );
        assert_eq!(
            command.required_bot_permissions,
            serenity::Permissions::KICK_MEMBERS
        );
        assert_eq!(command.parameters.len(), 2);
        assert_eq!(command.parameters[0].name, "miembro");
        assert!(command.parameters[0].required);
        assert_eq!(command.parameters[1].name, "motivo");
        assert!(!command.parameters[1].required);
    }

    #[test]
    fn clear_requiere_manage_messages_y_responde_efimero() {
        let command = clear();

        assert_slash_only(&command);
        assert_eq!(command.name, "clear");
        assert!(command.ephemeral);
        assert_eq!(
            command.default_member_permissions,
            serenity::Permissions::MANAGE_MESSAGES
        );
        assert_eq!(
            command.required_permissions,
            serenity::Permissions::MANAGE_MESSAGES
        );
        assert!(command.required_bot_permissions.contains(
            serenity::Permissions::MANAGE_MESSAGES | serenity::Permissions::READ_MESSAGE_HISTORY
        ));
        assert_eq!(command.parameters.len(), 1);
        assert_eq!(command.parameters[0].name, "cantidad");
        assert!(command.parameters[0].required);
    }

    #[test]
    fn parsea_emojis_animados_estaticos_y_unicode() {
        assert_eq!(
            parse_emoji("BLUE_CHECK_EMOJI", "<a:Britannico:1588704745185607850>").unwrap(),
            serenity::ReactionType::Custom {
                animated: true,
                id: serenity::EmojiId::new(1588704745185607850),
                name: Some("Britannico".to_owned()),
            }
        );
        assert_eq!(
            parse_emoji("RED_CHECK_EMOJI", "<:Estatico:123456789012345678>").unwrap(),
            serenity::ReactionType::Custom {
                animated: false,
                id: serenity::EmojiId::new(123456789012345678),
                name: Some("Estatico".to_owned()),
            }
        );
        assert_eq!(
            parse_emoji("UNICODE", "✅").unwrap(),
            serenity::ReactionType::Unicode("✅".to_owned())
        );
    }

    #[test]
    fn descripcion_de_verificacion_usa_emojis_y_menciones_de_rol() {
        let blue_emoji =
            parse_emoji("BLUE_CHECK_EMOJI", "<a:Britannico:1588704745185607850>").unwrap();
        let red_emoji =
            parse_emoji("RED_CHECK_EMOJI", "<a:Extranjero:1588704618605580298>").unwrap();

        let description = verification_description(
            &blue_emoji,
            serenity::RoleId::new(1434566418677895299),
            &red_emoji,
            serenity::RoleId::new(1436854152658554963),
        );

        assert_eq!(
            description,
            "***Si eres*** **ciudadano** ***de Britannia, reacciona al*** <a:Britannico:1588704745185607850> ***para obtener el rol de***\n<@&1434566418677895299>\n\n***Si eres de otra ciudad, reacciona al*** <a:Extranjero:1588704618605580298> ***para obtener el rol de***\n<@&1436854152658554963>"
        );
    }

    #[test]
    fn emojis_unicode_ignoran_el_selector_de_variacion() {
        let configured = parse_emoji("RED_CHECK_EMOJI", "✔️").unwrap();

        assert!(emoji_matches(
            &configured,
            &serenity::ReactionType::Unicode("✔".to_owned())
        ));
        assert!(!emoji_matches(
            &configured,
            &serenity::ReactionType::Unicode("❌".to_owned())
        ));
    }

    #[test]
    fn emojis_personalizados_se_comparan_por_id() {
        let configured = parse_emoji("BLUE_CHECK_EMOJI", "<:azul:123456789012345678>").unwrap();
        let same_id = serenity::ReactionType::Custom {
            animated: true,
            id: serenity::EmojiId::new(123456789012345678),
            name: Some("otro_nombre".to_owned()),
        };
        let other_id = serenity::ReactionType::Custom {
            animated: false,
            id: serenity::EmojiId::new(987654321098765432),
            name: Some("azul".to_owned()),
        };

        assert!(emoji_matches(&configured, &same_id));
        assert!(!emoji_matches(&configured, &other_id));
        assert!(!emoji_matches(
            &configured,
            &serenity::ReactionType::Unicode("✅".to_owned())
        ));
    }
}
