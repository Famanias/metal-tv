# Automatic clips

How Medal and Outplayed do it (looked up on 2026-12-29), and what Metal TV does.

## The others

| | Medal | Outplayed |
|---|---|---|
| Where events come from | The game's own match data or replay system, and plugins for some games ([source](https://medal.tv/auto-clipping)) | Overwolf's Game Events, for games it supports ([source](https://support.overwolf.com/support/solutions/articles/9000268210-outplayed-quick-set-up-guide)) |
| What's saved | The seconds around an event, from the same buffer as the clip hotkey, named after it ("Ace", "3K") | A clip for each event |
| Choices | On or off for each game and event | Events for each game, with up to 180 s before and after each ([source](https://support.overwolf.com/en/support/solutions/articles/9000208995-how-to-use-outplayed)) |
| While recording everything | A bookmark instead of a clip | A bookmark instead of a clip |

Overwolf's events are for apps on its own platform, so Metal TV can't build on them. Reading a game's memory is out too: it's against our rules, and anti-cheat software may ban players for it. What's left are the interfaces that games offer to everyone.

## Metal TV

| Game | Interface | What it says |
|---|---|---|
| Counter-Strike 2 | [Game State Integration](https://developer.valvesoftware.com/wiki/Counter-Strike:_Global_Offensive_Game_State_Integration): the game posts to an address on this PC | Kills this round |
| Dota 2 | The same, with [`-gamestateintegration`](https://support.overwolf.com/support/solutions/articles/9000212745-how-to-enable-game-state-integration-for-dota-2) as a launch option | Kills this match. Multi-kills are counted from the time between them |
| League of Legends | [Live Client Data API](https://developer.riotgames.com/docs/lol): asked on this PC during a match | Kills, multi-kills, stolen dragons, Barons and Heralds |

Two games that offer nothing like that are read from the picture Metal TV records anyway (`metal-core/sight.rs`). It needs neither the player's name nor a language:

| Game | What it looks for | In a recording of a real match |
|---|---|---|
| Valorant | Rows with a yellow frame at the killer's side, in the kill list at the top right | 4 of 4 kills, nothing else |
| Marvel Rivals | The KO banner at the right edge, which goes blank for 0.3 seconds with each kill | 10 of 10 kills, nothing else |

Marvel Rivals clips use the game's words: KO, Double, Triple, Quad, Penta, Hexa, and Unstoppable from the seventh kill.

Both were made and checked with the same single recording, at 720p, 1080p and 1440p. Other HUD settings, HDR and colour-blind modes may need changes.

As with Medal, the replay is the source, the clip is named after the event, and a recording only gets marks. Kills within 15 seconds of each other (25 in Counter-Strike 2 and Valorant) are one clip, which starts before the first and ends after the last.

### What's saved

Settings > Auto Clips has a switch for each game and a box for each multi-kill the game has a word for, and for League of Legends each kind of steal. The biggest kill of a fight decides: with only Triple Kill ticked, a fight that ends in a quadra kill isn't saved. The biggest box of a game stands for anything above it too. Settings from 0.4.7, which had one smallest multi-kill for all games, become the same boxes in every game.

A game that's turned off isn't asked, isn't looked at, and doesn't keep the file in its settings folder.

The pictures in that list are read from the player's PC: Steam's covers in `appcache\librarycache`, and the icons Riot's installer keeps in `ProgramData\Riot Games\Metadata`. Metal TV ships and downloads none, because [Riot's rules](https://www.riotgames.com/en/legal) don't allow its logos and art in other apps. Neither folder is documented, so a game without a picture shows its initials.

## Could come next

- **Rocket League** has an official [Stats API](https://www.rocketleague.com/developer/stats-api) on this PC, with goals and saves. Its page doesn't say which player is you, so that has to be tried in the game.
- **Overwatch, Fortnite, Apex Legends and others**: each needs its own sign in `sight.rs`, made from a recording with a few kills in it. A game that changes its look needs a new one.
