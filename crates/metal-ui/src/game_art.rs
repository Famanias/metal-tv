//! Pictures of the games that automatic clips know, from the games as they are on this PC. Metal TV
//! comes with none of them, and downloads none.

use egui::{ColorImage, Context, TextureFilter, TextureHandle, TextureOptions};
use metal_core::highlights::Game;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// Enough for how large they're shown, on any screen.
const WIDTH: u32 = 192;
const STEAM_COVERS: [&str; 2] = ["library_600x900.jpg", "library_capsule.jpg"];

pub struct GamePicture {
    pub texture: TextureHandle,
    /// Fills its space. An icon has to be shown whole.
    pub is_cover: bool,
}

#[derive(Default)]
pub struct GameArt {
    found: Vec<(Game, GamePicture)>,
    finding: Option<Receiver<(Game, ColorImage, bool)>>,
}

impl GameArt {
    /// The picture of `game`, once it has been read. The first call starts reading all of them.
    pub fn get(&mut self, ctx: &Context, game: Game) -> Option<&GamePicture> {
        let finding = self.finding.get_or_insert_with(|| {
            let (tx, rx) = channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let steam = metal_core::steam::steam_folder();
                let data = std::env::var_os("ProgramData").map(PathBuf::from);
                for game in Game::ALL {
                    let file = picture_file(game, steam.as_deref(), data.as_deref());
                    let Some(picture) = file.and_then(|file| read(&file)) else { continue };
                    if tx.send((game, picture, steam_id(game).is_some())).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            });
            rx
        });
        let options = TextureOptions { mipmap_mode: Some(TextureFilter::Linear), ..TextureOptions::LINEAR };
        for (game, picture, is_cover) in finding.try_iter() {
            let texture = ctx.load_texture(format!("game_{game:?}"), picture, options);
            self.found.push((game, GamePicture { texture, is_cover }));
        }
        self.found.iter().find(|(g, _)| *g == game).map(|(_, picture)| picture)
    }
}

fn steam_id(game: Game) -> Option<&'static str> {
    match game {
        Game::Cs2 => Some("730"),
        Game::Dota2 => Some("570"),
        Game::Rivals => Some("2767030"),
        Game::Valorant | Game::League => None,
    }
}

/// Steam keeps the covers of the player's games. Riot's installer keeps an icon of each of its own.
fn picture_file(game: Game, steam: Option<&Path>, program_data: Option<&Path>) -> Option<PathBuf> {
    if let Some(id) = steam_id(game) {
        let cache = steam?.join("appcache").join("librarycache");
        let covers = || STEAM_COVERS.into_iter();
        // All files used to be in one folder. Now each game has one, and there each cover may too.
        let mut places: Vec<PathBuf> = covers().map(|name| cache.join(format!("{id}_{name}"))).collect();
        for folder in std::iter::once(cache.join(id)).chain(inside(&cache.join(id))) {
            places.extend(covers().map(|name| folder.join(name)));
        }
        return places.into_iter().find(|file| file.is_file());
    }
    let products: &[&str] = if game == Game::Valorant { &["valorant."] } else { &["league_of_legends.", "lol."] };
    let folders = inside(&program_data?.join("Riot Games").join("Metadata"));
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ours = folders.into_iter().filter(|f| products.iter().any(|p| name(f).starts_with(p)));
    ours.flat_map(|folder| inside(&folder)).find(|file| name(file).ends_with(".ico"))
}

/// What's in a folder, always in the same order.
fn inside(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    paths
}

fn read(file: &Path) -> Option<ColorImage> {
    let picture = image::open(file).ok()?;
    let height = (picture.height() * WIDTH).div_ceil(picture.width().max(1));
    let picture = if picture.width() > WIDTH { picture.thumbnail_exact(WIDTH, height) } else { picture };
    let picture = picture.into_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, &picture))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_found_where_steam_and_riot_keep_them() {
        let dir = tempfile::tempdir().unwrap();
        let find = |game| picture_file(game, Some(dir.path()), Some(dir.path()));
        assert!(Game::ALL.into_iter().all(|g| find(g).is_none()));
        assert_eq!(picture_file(Game::Cs2, None, None), None);
        for (game, path) in [
            (Game::Cs2, "appcache/librarycache/730_library_600x900.jpg"),
            (Game::Dota2, "appcache/librarycache/570/library_600x900.jpg"),
            (Game::Rivals, "appcache/librarycache/2767030/0a1b2c/library_capsule.jpg"),
            (Game::Valorant, "Riot Games/Metadata/valorant.live/valorant.live.ico"),
            (Game::League, "Riot Games/Metadata/league_of_legends.live/league_of_legends.live.ico"),
        ] {
            let file = dir.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file.with_file_name("logo.png"), b"").unwrap();
            std::fs::write(&file, b"").unwrap();
            assert_eq!(find(game).as_deref().map(|f| f.components().collect::<PathBuf>()), Some(file.components().collect()));
            assert!(read(&file).is_none(), "a broken picture is left out");
        }
    }

    #[test]
    fn covers_are_made_small_and_icons_can_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let picture = image::RgbImage::from_pixel(600, 900, image::Rgb([200, 0, 0]));
        picture.save(dir.path().join("cover.jpg")).unwrap();
        assert_eq!(read(&dir.path().join("cover.jpg")).unwrap().size, [192, 288]);
        let icon = image::RgbaImage::from_pixel(64, 64, image::Rgba([0, 200, 0, 255]));
        icon.save(dir.path().join("game.ico")).unwrap();
        assert_eq!(read(&dir.path().join("game.ico")).unwrap().size, [64, 64]);
    }
}
