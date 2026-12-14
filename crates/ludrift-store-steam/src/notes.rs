//! Steam's notifications, told as Ludrift's: short, in Ludrift's words, about the user's games and
//! friends. Steam's messages about itself (its updates, its overlay, controllers, Steam Deck,
//! recordings, streaming) stay out: nothing says Steam runs underneath.

use ludrift_core::Notification;
use serde_json::Value;

/// The game whose finished download a notification is about.
pub fn finished_download(n: &Value) -> Option<u64> {
    (n["cls"] == "CClientNotificationDownloadCompleted")
        .then(|| n["app"].as_u64())
        .flatten()
}

/// One notification as [`crate::cdp::notifications`] describes it, as Ludrift tells it; `None` for
/// the kinds Ludrift leaves out.
pub fn to_notification(n: &Value) -> Option<Notification> {
    let d = &n["data"];
    let text = |k: &str| d[k].as_str().unwrap_or("").trim().to_string();
    let num = |k: &str| {
        d[k].as_f64()
            .or_else(|| d[k].as_str().and_then(|s| s.parse().ok()))
            .unwrap_or(0.0)
    };
    let filled = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let app = n["app"].as_u64().filter(|a| *a > 0);
    let game = filled(&n["app_name"]).unwrap_or_else(|| "A game".into());
    let who = filled(&n["who"]);
    let friend = || who.clone().unwrap_or_else(|| "A friend".into());
    let (title, body): (String, String) = if n["source"].as_u64() == Some(2) {
        // from Steam's servers: what's waiting for the user (its kind, as Steam names it)
        match n["kind"].as_str().unwrap_or("") {
            "Wishlist" => (game, "From your wishlist: on sale or out now.".into()),
            "Gift Received" => ("Gift received".into(), "A gift is waiting.".into()),
            "Friend Invite" => (
                who.unwrap_or_else(|| "Someone".into()),
                "Sent you a friend request.".into(),
            ),
            "Comment" => (
                "New comment".into(),
                "On your profile or your posts.".into(),
            ),
            "Trade Offer" => ("Trade offer".into(), "A new trade offer is waiting.".into()),
            "Async Game" => (game, "Your turn.".into()),
            "Playtest Invite" => (game, "You're invited to its playtest.".into()),
            "Family Invite" => ("Steam family".into(), "You're invited to a family.".into()),
            "Family Purchase Request"
            | "Parental Feature Request"
            | "Parental Playtime Request" => {
                ("Steam family".into(), "A request is waiting.".into())
            }
            "Family Purchase Response"
            | "Parental Feature Response"
            | "Parental Playtime Response" => {
                ("Steam family".into(), "Your request was answered.".into())
            }
            "Help Request" => (
                "Steam Support".into(),
                "Your help request has a reply.".into(),
            ),
            "Moderator Message" => ("Moderator message".into(), "A message is waiting.".into()),
            "Major Sale" => ("Steam sale".into(), "A major sale has started.".into()),
            _ => return None,
        }
    } else {
        match n["cls"].as_str().unwrap_or("") {
            "CClientNotificationDownloadCompleted" => {
                let done = if num("dlc_appid") > 0.0 {
                    "Its new content is downloaded."
                } else {
                    "Download complete."
                };
                (game, done.into())
            }
            "CClientNotificationAchievement" => {
                let name = text("name");
                let progress = (num("max_progress") > 0.0
                    && d["achieved"].as_bool() == Some(false))
                .then(|| format!("{} of {}", num("current_progress"), num("max_progress")));
                let title = match (&progress, name.is_empty()) {
                    (Some(p), false) => format!("{name}: {p}"),
                    (None, false) => format!("Achievement: {name}"),
                    _ => "Achievement unlocked".into(),
                };
                (title, sentence(&[&game, &text("description")]))
            }
            "CClientNotificationCloudSyncFailure" => {
                (game, "Saves didn't sync with the cloud.".into())
            }
            "CClientNotificationCloudSyncConflict" => {
                (game, "Saves differ between the cloud and this PC.".into())
            }
            "CClientNotificationFriendMessage" => (
                who.or_else(|| filled(&d["title"]))
                    .unwrap_or_else(|| "A friend".into()),
                text("body"),
            ),
            "CClientNotificationGroupChatMessage" => (
                filled(&d["title"]).unwrap_or_else(|| "Group chat".into()),
                text("body"),
            ),
            "CClientNotificationFriendOnline" => (friend(), "Online.".into()),
            "CClientNotificationFriendInGame" => (
                friend(),
                sentence(&[&format!("Playing {}", text("game_name"))]),
            ),
            "CClientNotificationFriendInvite" => (
                who.unwrap_or_else(|| "Someone".into()),
                "Sent you a friend request.".into(),
            ),
            "CClientNotificationFriendInviteRollup" => (
                "Friend requests".into(),
                format!("{} new.", num("new_invite_count")),
            ),
            "CClientNotificationGiftReceived" => match filled(&d["sender_name"]) {
                Some(from) => ("Gift received".into(), format!("From {from}.")),
                None => ("Gift received".into(), "A gift is waiting.".into()),
            },
            "CClientNotificationIncomingVoiceChat" => (friend(), "Calling.".into()),
            "CClientNotificationScreenshot" => (
                "Screenshot saved".into(),
                filled(&n["app_name"]).unwrap_or_default(),
            ),
            "CClientNotificationPlaytimeWarning" => {
                let unit = filled(&d["type"]).unwrap_or_else(|| "minutes".into());
                (
                    "Playtime".into(),
                    format!("{} {unit} left.", num("playtime_remaining")),
                )
            }
            "CClientNotificationTimedTrialRemaining" => {
                let left = ((num("allowed_seconds") - num("played_seconds")) / 60.0).max(0.0);
                (game, format!("Trial: {} minutes left.", left.round()))
            }
            "CClientNotificationFamilySharingStopPlaying" => (
                game,
                format!(
                    "Its owner wants to play: {} seconds left.",
                    num("seconds_remaining")
                ),
            ),
            "CClientNotificationLowDiskSpace" => (
                "Disk almost full".into(),
                "The games folder's drive is running out of space.".into(),
            ),
            "CClientNotificationItemAnnouncement" => (
                "New items".into(),
                format!("{} in your inventory.", num("new_item_count")),
            ),
            _ => return None,
        }
    };
    if title.trim().is_empty() {
        return None;
    }
    // one conversation, one notification: a friend's messages, a group chat's
    let group = match n["cls"].as_str().unwrap_or("") {
        "CClientNotificationFriendMessage" => {
            filled(&d["steamid"]).map(|s| format!("steam:chat:{s}"))
        }
        "CClientNotificationGroupChatMessage" => {
            filled(&d["chat_group_id"]).map(|g| format!("steam:group:{g}:{}", text("chat_id")))
        }
        _ => None,
    };
    Some(Notification {
        title,
        body: short(&body),
        game: app.map(|a| format!("steam:{a}")),
        group,
    })
}

/// Parts joined as sentences ("Cuphead. You placed 1st!"), empty ones left out.
fn sentence(parts: &[&str]) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(|p| {
            if p.ends_with(['.', '!', '?']) {
                p.to_string()
            } else {
                format!("{p}.")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// At most 300 characters (a long chat message), cut at a character.
fn short(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn note(v: Value) -> Option<Notification> {
        to_notification(&v)
    }

    // the notes below are what Steam's interface gave for its own test notifications
    #[test]
    fn games_notifications_name_the_game_and_open_it() {
        let n = note(json!({"id":"10000","type":1,"kind":"Download Complete",
            "cls":"CClientNotificationDownloadCompleted","source":1,
            "data":{"appid":268910,"dlc_appid":0},"app":268910,"app_name":"Cuphead"}))
        .unwrap();
        assert_eq!(n.title, "Cuphead");
        assert_eq!(n.body, "Download complete.");
        let raw = json!({"cls":"CClientNotificationDownloadCompleted","app":268910});
        assert_eq!(finished_download(&raw), Some(268910));
        let chat = json!({"cls":"CClientNotificationFriendMessage","app":268910});
        assert_eq!(finished_download(&chat), None);
        assert_eq!(n.game.as_deref(), Some("steam:268910"));

        let n = note(json!({"kind":"Achievement","cls":"CClientNotificationAchievement","source":1,
            "data":{"achievement_id":"1","appid":268910,"name":"won a race","description":"You placed 1st!",
                "achieved":true,"min_progress":0,"current_progress":0,"max_progress":0},
            "app":268910,"app_name":"Cuphead"}))
        .unwrap();
        assert_eq!(n.title, "Achievement: won a race");
        assert_eq!(n.body, "Cuphead. You placed 1st!");

        let n = note(
            json!({"kind":"Cloud Sync Failure","cls":"CClientNotificationCloudSyncFailure",
            "source":1,"data":{"appid":268910},"app":268910,"app_name":"Cuphead"}),
        )
        .unwrap();
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("Cuphead", "Saves didn't sync with the cloud.")
        );
    }

    #[test]
    fn friends_by_name_messages_as_written() {
        let n = note(json!({"kind":"Friend Message","cls":"CClientNotificationFriendMessage",
            "source":1,"data":{"steamid":"76561197960265729","title":"Ana","body":"hello from the test"},
            "who":"Ana"}))
        .unwrap();
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("Ana", "hello from the test")
        );
        assert_eq!(n.game, None);
        assert_eq!(n.group.as_deref(), Some("steam:chat:76561197960265729"));
        let n = note(json!({"cls":"CClientNotificationFriendInGame","source":1,
            "data":{"steamid":"1","game_name":"Portal 2"}}))
        .unwrap();
        assert_eq!(
            (n.title.as_str(), n.body.as_str()),
            ("A friend", "Playing Portal 2.")
        );
    }

    #[test]
    fn steams_own_messages_stay_out() {
        for cls in [
            "CClientNotificationOverlaySplashScreen",
            "CClientNotificationSystemUpdate",
            "CClientNotificationLoggedInAsUser",
            "CClientNotificationGameRecordingStart",
            "CClientNotificationSteamInputActionSetChanged",
            "",
        ] {
            assert_eq!(note(json!({"cls":cls,"source":1,"data":{}})), None, "{cls}");
        }
        assert_eq!(note(json!({"kind":"GRUM","source":2,"data":{}})), None);
    }

    #[test]
    fn whats_waiting_on_steams_servers() {
        let n = note(json!({"kind":"Wishlist","cls":"","source":2,
            "data":{"item":{"body":{"appid":570,"count":1}}},"app":570,"app_name":"Dota 2"}))
        .unwrap();
        assert_eq!(n.title, "Dota 2");
        assert_eq!(n.game.as_deref(), Some("steam:570"));
    }

    #[test]
    fn long_messages_are_cut() {
        let long = "a".repeat(400);
        let n = note(json!({"cls":"CClientNotificationFriendMessage","source":1,
            "data":{"body":long},"who":"Ana"}))
        .unwrap();
        assert_eq!(n.body.chars().count(), 301);
        assert!(n.body.ends_with('…'));
    }
}
