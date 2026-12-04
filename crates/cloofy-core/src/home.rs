//! The Home feed: shelves of playlists, albums, artists and podcasts picked for the user.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Home {
    pub greeting: String,
    /// Moods and kinds of music that narrow Home down, shown above its shelves the way
    /// music.youtube.com shows them. Empty for services without.
    #[serde(default)]
    pub chips: Vec<Chip>,
    pub shelves: Vec<Shelf>,
}

impl Home {
    /// This Home as the user arranged it: without the shelves titled as one of the hidden ones,
    /// whatever the case, and with the ones moved to the top or bottom there, in the order of
    /// their lists. The shortcuts stay first and can't be hidden, having no title. The other
    /// shelves keep the service's order.
    pub fn arranged(mut self, layout: &ShelfLayout) -> Self {
        let hidden = keys(&layout.hidden);
        let (top, bottom) = (keys(&layout.top), keys(&layout.bottom));
        self.shelves.retain(|shelf| shelf.shortcuts || !hidden.contains(&key(&shelf.title)));
        self.shelves.sort_by_key(|shelf| {
            let title = key(&shelf.title);
            let rank = |list: &[String]| list.iter().position(|t| *t == title);
            match (shelf.shortcuts, rank(&top), rank(&bottom)) {
                (true, _, _) => (0, 0),
                (_, Some(place), _) => (1, place),
                (_, _, Some(place)) => (3, place),
                _ => (2, 0),
            }
        });
        self
    }

    /// The chip Home is narrowed to, if any.
    pub fn chip(&self) -> Option<&Chip> {
        self.chips.iter().find(|chip| chip.selected)
    }
}

/// How the user arranged the shelves of Home, by their titles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShelfLayout {
    /// Shelves left out.
    pub hidden: Vec<String>,
    /// Shelves shown first, in this order.
    pub top: Vec<String>,
    /// Shelves shown last, in this order.
    pub bottom: Vec<String>,
}

impl ShelfLayout {
    /// Whether two titles name the same shelf: whatever the case and the spaces around.
    pub fn same(a: &str, b: &str) -> bool {
        key(a) == key(b)
    }
}

fn key(title: &str) -> String {
    title.trim().to_lowercase()
}

fn keys(titles: &[String]) -> Vec<String> {
    titles.iter().map(|title| key(title)).filter(|title| !title.is_empty()).collect()
}

/// A mood or kind of music Home can be narrowed to, e.g. "Relax".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    pub title: String,
    /// What the service needs to show Home for this chip.
    pub id: String,
    /// Whether this Home is the chip's.
    pub selected: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Shelf {
    pub uri: String,
    pub title: String,
    /// A line above the title, e.g. "THE BEST HITS FOR INSTANT MORNING ENERGY.".
    #[serde(default)]
    pub strapline: String,
    /// The compact grid of shortcuts at the top of Home.
    pub shortcuts: bool,
    /// Songs in columns of a few rows, like YouTube Music's Quick picks, instead of cards.
    #[serde(default)]
    pub songs: bool,
    /// What the shelf's Play all button plays, when it has one.
    #[serde(default)]
    pub play_all: Option<String>,
    pub items: Vec<HomeItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Playlist,
    Album,
    Artist,
    Audiobook,
    Podcast,
    Episode,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeItem {
    pub uri: String,
    pub kind: ItemKind,
    pub title: String,
    pub subtitle: String,
    pub image_url: Option<String>,
    /// Playlist owner, to tell own playlists from the service's.
    pub owner_id: String,
    pub owner_name: String,
    /// What to play: the show for an episode, the song for a song's radio, the item itself
    /// otherwise.
    pub context_uri: String,
}

impl HomeItem {
    /// A song shown as its radio: it plays at once, as in the services' own apps, and opens as
    /// the radio.
    pub fn is_song(&self) -> bool {
        self.kind == ItemKind::Playlist && self.context_uri != self.uri
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(title: &str, shortcuts: bool) -> Shelf {
        Shelf { title: title.into(), shortcuts, ..Shelf::default() }
    }

    fn titles(home: &Home) -> Vec<&str> {
        home.shelves.iter().map(|shelf| shelf.title.as_str()).collect()
    }

    #[test]
    fn hidden_shelves_go_by_title_and_the_shortcuts_stay() {
        let home = Home {
            shelves: vec![shelf("", true), shelf("Covers and remixes", false), shelf("Quick picks", false)],
            ..Home::default()
        };
        let layout =
            ShelfLayout { hidden: vec!["covers and Remixes ".into(), String::new()], ..ShelfLayout::default() };
        assert_eq!(titles(&home.clone().arranged(&layout)), ["", "Quick picks"]);
        assert_eq!(home.arranged(&ShelfLayout::default()).shelves.len(), 3);
    }

    /// #31: "Covers and remixes" always came first.
    #[test]
    fn moved_shelves_go_to_the_top_or_bottom_in_the_order_of_their_lists() {
        let home = Home {
            shelves: [
                "",
                "Covers and remixes",
                "Quick picks",
                "Mixed for you",
                "Albums for you",
                "Forgotten favorites",
            ]
            .iter()
            .map(|title| shelf(title, title.is_empty()))
            .collect(),
            ..Home::default()
        };
        let layout = ShelfLayout {
            hidden: vec!["Albums for you".into()],
            top: vec!["forgotten favorites".into(), "Quick picks".into(), "Not on this Home".into()],
            bottom: vec!["Covers and remixes ".into()],
        };
        assert_eq!(
            titles(&home.arranged(&layout)),
            ["", "Forgotten favorites", "Quick picks", "Mixed for you", "Covers and remixes"]
        );
    }
}
