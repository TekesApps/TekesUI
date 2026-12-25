//! A host-supplied player is a separate opt-in catalog. No decoder, network
//! client, playback policy or global asset cache is linked by the renderer.
use super::*;
use serde_json::{Value, json};

pub const MEDIA_CATALOG_ID: &str =
    "https://tekes.app/a2ui/v1_0/catalogs/basic-media-v1/catalog.json";

/// Borrowed request for a single local player. The host must authorize URLs,
/// bind callbacks to this surface generation and stop the player on unmount.
/// Debug output omits URLs and free text, including signed query strings.
pub struct MediaPlayerRequest<'a> {
    pub surface: &'a SurfaceInstanceKey,
    pub component_id: ComponentId,
    pub kind: MediaPlayerKind,
    pub url: &'a str,
    pub poster_url: Option<&'a str>,
    pub description: Option<&'a str>,
}

impl fmt::Debug for MediaPlayerRequest<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaPlayerRequest")
            .field("component_id", &self.component_id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaPlayerKind {
    Video,
    Audio,
}

/// Returns a native, initially paused player, or None if this host denies
/// playback. Construction may be speculative, so it must not start playback.
pub trait MediaPlayerHost: fmt::Debug {
    /// Report a rejected binding without exposing the URL or its query.
    fn url_blocked(
        &self,
        surface: &SurfaceInstanceKey,
        id: ComponentId,
        diagnostic: UrlBlockedDiagnostic,
    );

    fn player(&self, request: MediaPlayerRequest<'_>) -> Option<Box<dyn Component>>;
}

/// Register only when the host supports both player types. Use @catalogId
/// on media nodes to compose them with the Basic Core layout catalog.
pub fn build_media_catalog(host: Arc<dyn MediaPlayerHost>) -> LocalCatalog {
    let mut catalog = LocalCatalog::new(MEDIA_CATALOG_ID, crate::A2UI_PROTOCOL_VERSION);
    for kind in [MediaPlayerKind::Video, MediaPlayerKind::Audio] {
        catalog.register_component(PlayerAdapter {
            kind,
            host: Arc::clone(&host),
        });
    }
    catalog
}

pub fn media_catalog_definition() -> Value {
    let url = json!({"$ref":"common_types.json#/$defs/DynamicString","x-a2ui-url-context":"media"});
    json!({
        "$schema":"https://json-schema.org/draft/2020-12/schema",
        "$id":MEDIA_CATALOG_ID,
        "catalogId":MEDIA_CATALOG_ID,
        "protocolVersion":crate::A2UI_PROTOCOL_VERSION,
        "title":"TekesUI host media players",
        "components":{
            "Video":{"type":"object","properties":{
                "component":{"const":"Video"},"url":url,"posterUrl":url,
                "weight":{"type":"number","exclusiveMinimum":0}
            },"required":["component","url"]},
            "AudioPlayer":{"type":"object","properties":{
                "component":{"const":"AudioPlayer"},"url":url,
                "description":{"$ref":"common_types.json#/$defs/DynamicString"},
                "weight":{"type":"number","exclusiveMinimum":0}
            },"required":["component","url"]}
        }
    })
}

#[derive(Debug)]
struct PlayerAdapter {
    kind: MediaPlayerKind,
    host: Arc<dyn MediaPlayerHost>,
}

impl CatalogComponentAdapter for PlayerAdapter {
    fn component_type(&self) -> &'static str {
        match self.kind {
            MediaPlayerKind::Video => "Video",
            MediaPlayerKind::Audio => "AudioPlayer",
        }
    }

    fn allowed_children(&self) -> Option<&[&str]> {
        Some(&[])
    }
    fn is_interactive(&self) -> bool {
        true
    }

    fn build(
        &self,
        ctx: &BuildContext<'_>,
        id: ComponentId,
        _: Vec<Content>,
    ) -> Result<Content, RuntimeError> {
        // Bindings are resolved after protocol validation. Revalidate their
        // values here before invoking any host code. A blocked poster is omitted.
        let media = |key: &str, mime: &str| {
            let url = ctx.props.get(key)?.as_str()?;
            let result = validate_media_url(url).and_then(|_| {
                if let Some((scheme, body)) = url.split_once(':')
                    && scheme.eq_ignore_ascii_case("data")
                    && !body
                        .get(..mime.len())
                        .is_some_and(|s| s.eq_ignore_ascii_case(mime))
                {
                    return Err(UrlBlockedDiagnostic {
                        code: "URL_BLOCKED",
                        context: crate::UrlContext::Media,
                        reason: "incompatible data URL media type",
                        redacted_scheme: "data:".into(),
                    });
                }
                Ok(url)
            });
            result
                .map_err(|diagnostic| self.host.url_blocked(ctx.surface, id, diagnostic))
                .ok()
        };
        let video = self.kind == MediaPlayerKind::Video;
        let player = media("url", if video { "video/" } else { "audio/" }).and_then(|url| {
            self.host.player(MediaPlayerRequest {
                surface: ctx.surface,
                component_id: id,
                kind: self.kind,
                url,
                poster_url: if video {
                    media("posterUrl", "image/")
                } else {
                    None
                },
                description: ctx.props.get("description").and_then(DynamicValue::as_str),
            })
        });
        match player {
            Some(inner) => Ok(Content::new(
                id,
                A2uiAccessibleWrapper {
                    inner,
                    label: ctx.accessibility.label.clone(),
                    description: ctx.accessibility.description.clone(),
                    hidden: ctx.accessibility.hidden,
                    feedback: None,
                },
            )),
            None => Ok(wrap_with_a11y(
                id,
                TextContent::new(if video {
                    "视频不可用"
                } else {
                    "音频不可用"
                }),
                ctx,
            )),
        }
    }
    fn update(&self, _: &BuildContext<'_>, _: &mut Content) -> Result<UpdateOutcome, RuntimeError> {
        // Called only when resolved input changes. Never reuse a player for
        // a different asset or retain its callbacks after the old node retires.
        Ok(UpdateOutcome::NeedsRebuild)
    }
}
