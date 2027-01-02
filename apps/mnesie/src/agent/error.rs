use std::fmt::{Display, Formatter};

use anyhow::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentErrorCode {
    InvalidDeriveTarget,
    InvalidRecipeOutput,
    InvalidRecipeCitation,
    InvalidRetry,
    ProviderNotAllowed,
    RecipeNotAllowed,
    SensitiveParameters,
    DownloadBudgetExceeded,
    DiskBudgetExceeded,
    NavigationFailed,
    PortRefused,
    PrivateTargetRefused,
    RendererFirefoxUnavailable,
    RendererChromiumUnavailable,
    RendererUnknown,
    UrlCredentialsRefused,
    UrlHostRefused,
    UrlSchemeRefused,
    WebsocketRefused,
    ProxySchemeRefused,
    ProxyTargetRefused,
    DnsResolutionFailed,
    NotAPage,
    PageMoved,
    ProfilePrivate,
    ProfileUnavailable,
    /// Une nouvelle tentative échouerait de la même façon.
    YoutubeRefused,
    YoutubeNotReady,
    /// Un fichier de la personne, qu'elle garde sur ce PC.
    DocumentKeptHere,
    AiAddressRefused,
    AiKeyMissing,
    AiKeyRefused,
    AiKeyringLocked,
    AiCreditExhausted,
    AiRateLimited,
    AiModelUnknown,
    AiImagesUnread,
    AiAnswerInvalid,
    AiAnswerRefused,
    AiUnreachable,
    AiTooSlow,
}

impl AgentErrorCode {
    /// Ce qui peut mal se passer avec l'IA choisie par la personne.
    const AI: [Self; 12] = [
        Self::AiAddressRefused,
        Self::AiKeyMissing,
        Self::AiKeyRefused,
        Self::AiKeyringLocked,
        Self::AiCreditExhausted,
        Self::AiRateLimited,
        Self::AiModelUnknown,
        Self::AiImagesUnread,
        Self::AiAnswerInvalid,
        Self::AiAnswerRefused,
        Self::AiUnreachable,
        Self::AiTooSlow,
    ];

    /// Ce que seule la personne peut régler. Redemander avant échouerait de la même façon.
    pub const AI_BLOCKED: [Self; 6] = [
        Self::AiAddressRefused,
        Self::AiKeyMissing,
        Self::AiKeyRefused,
        Self::AiKeyringLocked,
        Self::AiCreditExhausted,
        Self::AiModelUnknown,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidDeriveTarget => "invalid_derive_target",
            Self::InvalidRecipeOutput => "invalid_recipe_output",
            Self::InvalidRecipeCitation => "invalid_recipe_citation",
            Self::InvalidRetry => "invalid_retry",
            Self::ProviderNotAllowed => "provider_not_allowed",
            Self::RecipeNotAllowed => "recipe_not_allowed",
            Self::SensitiveParameters => "sensitive_parameters",
            Self::DownloadBudgetExceeded => "web_download_budget_exceeded",
            Self::DiskBudgetExceeded => "web_disk_budget_exceeded",
            Self::NavigationFailed => "web_navigation_failed",
            Self::PortRefused => "web_port_refused",
            Self::PrivateTargetRefused => "web_private_target_refused",
            Self::RendererFirefoxUnavailable => "web_renderer_firefox_unavailable",
            Self::RendererChromiumUnavailable => "web_renderer_chromium_unavailable",
            Self::RendererUnknown => "web_renderer_unknown",
            Self::UrlCredentialsRefused => "web_url_credentials_refused",
            Self::UrlHostRefused => "web_url_host_refused",
            Self::UrlSchemeRefused => "web_url_scheme_refused",
            Self::WebsocketRefused => "web_websocket_refused",
            Self::ProxySchemeRefused => "web_proxy_scheme_refused",
            Self::ProxyTargetRefused => "web_proxy_target_refused",
            Self::DnsResolutionFailed => "web_dns_resolution_failed",
            Self::NotAPage => "web_not_a_page",
            Self::PageMoved => "web_page_moved",
            Self::ProfilePrivate => "instagram_profile_private",
            Self::ProfileUnavailable => "instagram_profile_unavailable",
            Self::YoutubeRefused => "youtube_video_refused",
            Self::YoutubeNotReady => "youtube_video_not_ready",
            Self::DocumentKeptHere => "document_kept_here",
            Self::AiAddressRefused => "ai_address_refused",
            Self::AiKeyMissing => "ai_key_missing",
            Self::AiKeyringLocked => "ai_keyring_locked",
            Self::AiImagesUnread => "ai_images_unread",
            Self::AiKeyRefused => "ai_key_refused",
            Self::AiCreditExhausted => "ai_credit_exhausted",
            Self::AiRateLimited => "ai_rate_limited",
            Self::AiModelUnknown => "ai_model_unknown",
            Self::AiAnswerInvalid => "ai_answer_invalid",
            Self::AiAnswerRefused => "ai_answer_refused",
            Self::AiUnreachable => "ai_unreachable",
            Self::AiTooSlow => "ai_too_slow",
        }
    }

    pub fn from_renderer_code(value: &str) -> Option<Self> {
        match value {
            "web_download_budget_exceeded" => Some(Self::DownloadBudgetExceeded),
            "web_disk_budget_exceeded" => Some(Self::DiskBudgetExceeded),
            "web_navigation_failed" => Some(Self::NavigationFailed),
            "web_port_refused" => Some(Self::PortRefused),
            "web_private_target_refused" => Some(Self::PrivateTargetRefused),
            "web_renderer_firefox_unavailable" => Some(Self::RendererFirefoxUnavailable),
            "web_renderer_chromium_unavailable" => Some(Self::RendererChromiumUnavailable),
            "web_renderer_unknown" => Some(Self::RendererUnknown),
            "web_url_credentials_refused" => Some(Self::UrlCredentialsRefused),
            "web_url_scheme_refused" => Some(Self::UrlSchemeRefused),
            "web_websocket_refused" => Some(Self::WebsocketRefused),
            "web_proxy_scheme_refused" => Some(Self::ProxySchemeRefused),
            "web_proxy_target_refused" => Some(Self::ProxyTargetRefused),
            "web_dns_resolution_failed" => Some(Self::DnsResolutionFailed),
            "web_not_a_page" => Some(Self::NotAPage),
            _ => None,
        }
    }

    /// Le code écrit en tête de l'erreur d'un Provider qui appelle un modèle. Ses autres
    /// messages peuvent le précéder.
    pub fn from_ai_error(messages: &str) -> Option<Self> {
        messages.lines().rev().find_map(|line| {
            let (code, _) = line.split_once(':')?;
            Self::AI
                .into_iter()
                .find(|candidate| candidate.as_str() == code)
        })
    }
}

#[derive(Debug)]
pub struct CodedError {
    pub(super) code: AgentErrorCode,
    message: String,
}

impl CodedError {
    pub const fn code(&self) -> AgentErrorCode {
        self.code
    }
}

impl Display for CodedError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for CodedError {}

pub fn coded_error(code: AgentErrorCode, message: impl Into<String>) -> Error {
    CodedError {
        code,
        message: message.into(),
    }
    .into()
}
