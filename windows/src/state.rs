//! 服务器推送的状态，以及把它变成看板上的文字。文字要和网页版 public/common.js 保持一致。

use serde::Deserialize;

const HOUR_MS: i64 = 3_600_000;

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Red,
    Yellow,
    Green,
}

#[derive(Deserialize)]
pub struct Dock {
    pub id: u32,
    pub status: Status,
    pub activity: String,
    pub container: String,
    pub since: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct State {
    pub docks: Vec<Dock>,
    pub now: i64,
    pub overdue_hours: f64,
}

#[derive(PartialEq)]
pub struct Tile {
    pub no: String,
    pub status: Status,
    pub label: String,
    pub label_en: &'static str,
    /// None 是空闲，不显示柜号；空字符串是柜号未填
    pub container: Option<String>,
    pub elapsed: String,
    pub late: bool,
}

/// 屏幕上的全部内容。和上一次相同就不用重画
#[derive(PartialEq)]
pub struct View {
    pub tiles: Vec<Tile>,
    pub counts: [usize; 3],
    pub clock: String,
    pub online: bool,
}

impl View {
    pub fn new(state: Option<&State>, now: i64, clock: String, online: bool) -> View {
        let mut counts = [0; 3];
        let mut tiles = Vec::new();
        if let Some(state) = state {
            for dock in &state.docks {
                counts[dock.status as usize] += 1;
                tiles.push(Tile::new(dock, now, state.overdue_hours));
            }
        }
        View { tiles, counts, clock, online }
    }
}

impl Tile {
    fn new(dock: &Dock, now: i64, overdue_hours: f64) -> Tile {
        let label = match dock.status {
            Status::Red => "满柜未动",
            Status::Green => "空闲",
            Status::Yellow => &dock.activity,
        };
        let elapsed = now - dock.since;
        Tile {
            no: dock.id.to_string(),
            status: dock.status,
            label: label.to_string(),
            label_en: english(label),
            container: (dock.status != Status::Green).then(|| dock.container.clone()),
            elapsed: duration(elapsed),
            late: dock.status == Status::Red && elapsed as f64 >= overdue_hours * HOUR_MS as f64,
        }
    }
}

/// 自己填的内容没有英文，返回空
fn english(label: &str) -> &'static str {
    match label {
        "满柜未动" => "Full, waiting",
        "空闲" => "Available",
        "拆柜中" => "Devanning",
        "出货中" => "Shipping",
        "卸货中" => "Unloading",
        "已装车" => "Loaded",
        "空柜" => "Empty container",
        _ => "",
    }
}

/// 计时只用英文
fn duration(ms: i64) -> String {
    let minutes = (ms / 60_000).max(0);
    let (hours, days) = (minutes / 60, minutes / 1440);
    let pair = |a: i64, a_unit: &str, b: i64, b_unit: &str| match b {
        0 => format!("{a}{a_unit}"),
        _ => format!("{a}{a_unit} {b}{b_unit}"),
    };
    match minutes {
        0 => "Just now".to_string(),
        1..=59 => format!("{minutes}m"),
        60..=1439 => pair(hours, "h", minutes % 60, "m"),
        _ => pair(days, "d", hours % 24, "h"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_matches_web_board() {
        let m = 60_000;
        for (ms, text) in [
            (-5, "Just now"),
            (59_999, "Just now"),
            (m, "1m"),
            (60 * m, "1h"),
            (192 * m, "3h 12m"),
            (1440 * m, "1d"),
            (1440 * m + 59 * m, "1d"),
            (13 * 1440 * m - m, "12d 23h"),
        ] {
            assert_eq!(duration(ms), text);
        }
    }

    #[test]
    fn view_from_server_json() {
        let state: State = serde_json::from_str(
            r#"{"docks":[
                {"id":23,"status":"red","activity":"","container":"MSKU7382915","since":0,"version":4},
                {"id":24,"status":"yellow","activity":"贴标签","container":"","since":0,"version":1},
                {"id":25,"status":"green","activity":"","container":"","since":0,"version":1}],
              "now":7200000,"overdueHours":2,"build":"x"}"#,
        )
        .unwrap();
        let view = View::new(Some(&state), state.now, "08:00".into(), true);
        assert_eq!(view.counts, [1, 1, 1]);
        assert!(view.tiles[0].late && !view.tiles[1].late);
        assert_eq!(view.tiles[0].label_en, "Full, waiting");
        assert_eq!((view.tiles[1].label.as_str(), view.tiles[1].label_en), ("贴标签", ""));
        assert_eq!(view.tiles[1].container.as_deref(), Some(""));
        assert_eq!(view.tiles[2].container, None);
    }
}
