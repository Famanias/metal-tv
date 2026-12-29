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

As with Medal, the replay is the source, the clip is named after the event, and a recording only gets marks. Kills within 15 seconds of each other are one clip, which starts before the first and ends after the last.

## Could come next

- **Rocket League** has an official [Stats API](https://www.rocketleague.com/developer/stats-api) on this PC, with goals and saves. Its page doesn't say which player is you, so that has to be tried in the game.
- **Valorant, Fortnite, Overwatch and others**: we haven't found an official local interface that reports kills during a match. The alternative is recognising the kill banner in the picture, which costs performance and breaks when a game changes its look.
