//! Semantic names keep artwork and vendor names out of product code.
//! UI shapes from Myna UI via Iconify, provider marks from Lobe Icons.
use rune::{Color, El, Icon, icon};

#[derive(Clone, Copy)]
pub enum Symbol {
    Settings,
    Back,
    Open,
    Sort,
    Search,
    Comments,
    Bubble,
    Delete,
    History,
    Revert,
    Duplicate,
    Iteration,
    Info,
    FrameActions,
    Breakpoints,
    FollowAgent,
    Play,
    Stop,
    Favorite,
    FavoriteFilled,
    Close,
    Selected,
    ConfirmProject,
    Create,
    ChatGpt,
    Projects,
    Link,
    AddLink,
    Unlink,
    Send,
    Locate,
    Claude,
}

impl Symbol {
    fn source(self) -> &'static Icon {
        macro_rules! asset {
            ($name:literal) => {{
                static ASSET: Icon = Icon::svg(
                    concat!("hoop-", $name),
                    include_str!(concat!("../assets/", $name, ".svg")),
                );
                &ASSET
            }};
        }
        match self {
            Self::Settings => asset!("cog"),
            Self::Back => asset!("chevron-left"),
            Self::Open => asset!("chevron-right"),
            Self::Sort => asset!("chevron-down"),
            Self::Search => asset!("search"),
            Self::Comments => asset!("chat"),
            Self::Bubble => asset!("bubble"),
            Self::Delete => asset!("trash"),
            Self::History => asset!("history"),
            Self::Revert => asset!("revert"),
            Self::Duplicate => asset!("duplicate"),
            Self::Iteration => asset!("iteration"),
            Self::Info => asset!("info"),
            Self::FrameActions => asset!("ellipsis"),
            Self::Breakpoints => asset!("breakpoints"),
            Self::FollowAgent => asset!("follow-agent"),
            Self::Play => asset!("play"),
            Self::Stop => asset!("stop"),
            Self::Favorite => asset!("heart"),
            Self::FavoriteFilled => asset!("heart-filled"),
            Self::Close => asset!("x"),
            Self::Selected => asset!("check"),
            Self::ConfirmProject => asset!("confirm-project"),
            Self::Create => asset!("plus"),
            Self::ChatGpt => asset!("chatgpt"),
            Self::Projects => asset!("projects"),
            Self::AddLink => asset!("add-link"),
            Self::Unlink => asset!("unlink"),
            Self::Link => asset!("link"),
            Self::Send => asset!("send"),
            Self::Locate => asset!("locate"),
            Self::Claude => asset!("claude"),
        }
    }

    pub(crate) fn draw(self, size: f32, color: Color) -> El {
        icon(self.source(), size).color(color).a11y_hidden()
    }
}
