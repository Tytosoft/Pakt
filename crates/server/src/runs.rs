//! Integration runs for the dashboard: deliveries of the agent per system and passes of the
//! ticket system. From these the status timeline of the last 24 hours is built.

use model::dto::{RunLane, RunSegment, RunState, System};
use sqlx::PgConnection;

/// Timeline segments: 48 half hours.
pub const BUCKETS: usize = 48;
pub const BUCKET_SECS: i64 = 1800;
/// The agent runs every 15 minutes; after an hour without a delivery the system counts as silent.
pub const STALE_SECS: i64 = 3600;
/// How long runs are kept.
const KEEP_DAYS: i32 = 30;

pub async fn record(
    conn: &mut PgConnection,
    system: &str,
    connector: Option<i64>,
    source: &str,
    state: &str,
    detail: &str,
) -> Result<(), sqlx::Error> {
    let detail: String = detail.chars().filter(|c| !c.is_control()).take(300).collect();
    let source: String = source.chars().filter(|c| !c.is_control()).take(100).collect();
    sqlx::query("INSERT INTO connector_runs (system, connector_id, source, state, detail) VALUES ($1, $2, $3, $4, $5)")
        .bind(system)
        .bind(connector)
        .bind(&source)
        .bind(state)
        .bind(&detail)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM connector_runs WHERE system = $1 AND at < now() - make_interval(days => $2)")
        .bind(system)
        .bind(KEEP_DAYS)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// A run: timestamp (Unix seconds), status, message.
#[derive(Clone, Debug)]
pub struct Run {
    pub at: i64,
    pub state: RunState,
    pub detail: String,
}

/// Status per segment. `edges` are the boundaries (one value more than segments), `runs` sorted by
/// time, including a run before the first segment. A segment shows the worst run within it,
/// otherwise the last one before it; if that is older than `stale` (agent only), it counts as "no run".
pub fn buckets(runs: &[Run], edges: &[i64], stale: Option<i64>) -> Vec<(RunState, String)> {
    edges
        .windows(2)
        .map(|w| {
            let (from, to) = (w[0], w[1]);
            let inside: Vec<&Run> = runs.iter().filter(|r| r.at > from && r.at <= to).collect();
            if let Some(worst) = inside.iter().max_by_key(|r| r.state) {
                return (worst.state, worst.detail.clone());
            }
            match runs.iter().rev().find(|r| r.at <= from) {
                Some(last) if stale.is_none_or(|limit| to - last.at <= limit) => (last.state, String::new()),
                _ => (RunState::None, String::new()),
            }
        })
        .collect()
}

/// Merges equal segments. `labels` are the times of the boundaries.
pub fn segments(states: &[(RunState, String)], labels: &[String]) -> Vec<RunSegment> {
    let mut out: Vec<(RunState, usize, usize, String)> = Vec::new();
    for (index, (state, detail)) in states.iter().enumerate() {
        match out.last_mut() {
            Some(last) if last.0 == *state => {
                last.2 = index;
                if last.3.is_empty() {
                    last.3.clone_from(detail);
                }
            }
            _ => out.push((*state, index, index, detail.clone())),
        }
    }
    out.into_iter()
        .map(|(state, first, last, detail)| {
            let from = labels.get(first).map(String::as_str).unwrap_or("");
            let to = labels.get(last + 1).map(String::as_str).unwrap_or("");
            let mut title = format!("{} · {from}–{to}", state.label());
            if !detail.is_empty() {
                title.push_str(&format!(" · {detail}"));
            }
            RunSegment { state, size: (last - first + 1) as u32, title }
        })
        .collect()
}

/// Format elapsed time for display. The UI translates the result using en.tsv.
pub fn ago(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 90 {
        "gerade eben".into()
    } else if secs < 5400 {
        format!("vor {} min", (secs + 30) / 60)
    } else if secs < 172_800 {
        format!("vor {} Std.", (secs + 1800) / 3600)
    } else {
        format!("vor {} Tagen", secs / 86_400)
    }
}

pub fn system_label(system: &str) -> String {
    if system == "ticket" { "Ticketsystem".into() } else { System::parse(system).label().into() }
}

/// The timelines of all systems with runs in the last 24 hours (or earlier).
pub async fn lanes(conn: &mut PgConnection) -> Result<(Vec<RunLane>, Vec<String>), sqlx::Error> {
    let (now, edge_labels): (i64, Vec<String>) = {
        let now: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint").fetch_one(&mut *conn).await?;
        let labels: Vec<String> = sqlx::query_scalar(
            "SELECT to_char(to_timestamp($1::bigint - (48 - g) * 1800), 'HH24:MI') FROM generate_series(0, 48) AS g ORDER BY g",
        )
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
        (now, labels)
    };
    let edges: Vec<i64> = (0..=BUCKETS as i64).map(|g| now - (BUCKETS as i64 - g) * BUCKET_SECS).collect();
    let rows: Vec<(String, i64, String, String, String, String)> = sqlx::query_as(
        "SELECT r.system, extract(epoch FROM r.at)::bigint, r.state, r.detail, r.source, to_char(r.at, 'HH24:MI')
         FROM connector_runs r
         WHERE r.at > now() - interval '24 hours'
            OR r.id IN (SELECT DISTINCT ON (system) id FROM connector_runs WHERE at <= now() - interval '24 hours' ORDER BY system, at DESC)
         ORDER BY r.system, r.at",
    )
    .fetch_all(&mut *conn)
    .await?;
    let order = ["ad", "entra", "files", "exchange", "ticket"];
    let mut lanes = Vec::new();
    for system in order {
        let mine: Vec<&(String, i64, String, String, String, String)> = rows.iter().filter(|r| r.0 == system).collect();
        let Some(last) = mine.last() else { continue };
        let runs: Vec<Run> =
            mine.iter().map(|r| Run { at: r.1, state: RunState::parse(&r.2), detail: r.3.clone() }).collect();
        // The ticket system only reports when there is something to do: silence is normal there.
        let stale = (system != "ticket").then_some(STALE_SECS);
        let states = buckets(&runs, &edges, stale);
        let state = states.last().map(|s| s.0).unwrap_or(RunState::None);
        let last_state = RunState::parse(&last.2);
        let text = match state {
            RunState::None => format!("schweigt seit {}", last.5),
            _ if last_state == RunState::Ok => format!("ok · {}", ago(now - last.1)),
            _ => format!("{} · {}", last_state.label(), ago(now - last.1)),
        };
        lanes.push(RunLane {
            system: system.into(),
            label: system_label(system),
            source: last.4.clone(),
            segments: segments(&states, &edge_labels),
            state,
            last: text,
        });
    }
    let axis = [0usize, 16, 32, 48].iter().filter_map(|i| edge_labels.get(*i).cloned()).collect();
    Ok((lanes, axis))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(at: i64, state: RunState) -> Run {
        Run { at, state, detail: String::new() }
    }

    #[test]
    fn worst_run_in_bucket_wins() {
        let runs = [run(5, RunState::Ok), run(7, RunState::Error), run(8, RunState::Ok)];
        let states = buckets(&runs, &[0, 10], None);
        assert_eq!(states[0].0, RunState::Error);
    }

    #[test]
    fn state_carries_until_stale() {
        let runs = [run(0, RunState::Ok)];
        let states = buckets(&runs, &[0, 10, 20, 30, 40], Some(25));
        let only: Vec<RunState> = states.iter().map(|s| s.0).collect();
        assert_eq!(only, [RunState::Ok, RunState::Ok, RunState::None, RunState::None]);
    }

    #[test]
    fn without_limit_state_carries() {
        let runs = [run(0, RunState::Warn)];
        let states = buckets(&runs, &[0, 100, 200], None);
        assert!(states.iter().all(|s| s.0 == RunState::Warn));
    }

    #[test]
    fn nothing_before_first_run() {
        let runs = [run(15, RunState::Ok)];
        let only: Vec<RunState> = buckets(&runs, &[0, 10, 20], Some(100)).iter().map(|s| s.0).collect();
        assert_eq!(only, [RunState::None, RunState::Ok]);
    }

    #[test]
    fn segments_merge_and_label() {
        let states = vec![
            (RunState::Ok, String::new()),
            (RunState::Ok, String::new()),
            (RunState::Error, "503".to_string()),
            (RunState::Ok, String::new()),
        ];
        let labels: Vec<String> = ["08:00", "08:30", "09:00", "09:30", "10:00"].iter().map(|s| s.to_string()).collect();
        let segs = segments(&states, &labels);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].size, 2);
        assert_eq!(segs[0].title, "ok · 08:00–09:00");
        assert_eq!(segs[1].title, "Fehler · 09:00–09:30 · 503");
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(30), "gerade eben");
        assert_eq!(ago(240), "vor 4 min");
        assert_eq!(ago(3 * 3600), "vor 3 Std.");
        assert_eq!(ago(3 * 86_400), "vor 3 Tagen");
    }
}
