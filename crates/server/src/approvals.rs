//! Approval chains. A request has a chain of steps (managers, manage in area,
//! owner, second person). Whoever approves fulfils all open steps they qualify for;
//! "second person" is only fulfilled by someone who has not already given "manage in area".
//!
//! Never decide: whoever submitted the request, the person themselves (linked account) and whoever
//! has already approved. Delegation: whoever deputises for another account can approve on its
//! behalf, with its levels; both then count as involved.

use std::collections::HashMap;

use model::access::Level;
use model::dto::{Risk, Step, StepView};
use serde::Deserialize;
use sqlx::{PgConnection, PgPool};

use crate::access;
use crate::auth::Viewer;

// ---------------------------------------------------------------- Chains

/// Default: manage in area, owner if present, for high risk a second person.
pub fn default_chain(risk: Risk, has_owner: bool) -> Vec<Step> {
    let mut chain = vec![Step::Area];
    if has_owner {
        chain.push(Step::Owner);
    }
    if risk == Risk::High {
        chain.push(Step::Second);
    }
    chain
}

/// "My team": if the manager submits the request themselves, their "managers" step counts as fulfilled – but only
/// if another step remains open afterwards. That way at least one other person always decides.
pub fn team_prefill(chain: &[Step]) -> bool {
    chain.contains(&Step::Manager) && chain.iter().any(|step| *step != Step::Manager)
}

pub fn parse(values: &[String]) -> Vec<Step> {
    values.iter().filter_map(|value| Step::parse(value)).collect()
}

pub fn slugs(steps: &[Step]) -> Vec<String> {
    steps.iter().map(|step| step.slug().to_string()).collect()
}

/// Validate a custom chain and bring it into the fixed order. Empty means default.
pub fn check(steps: &[Step]) -> Result<Vec<Step>, &'static str> {
    let ordered: Vec<Step> = Step::ALL.into_iter().filter(|step| steps.contains(step)).collect();
    if ordered.contains(&Step::Second) && !ordered.contains(&Step::Area) {
        return Err("„Zweite Person“ geht nur zusammen mit „Verwalten im Bereich“.");
    }
    Ok(ordered)
}

/// Chain for a request: custom chain of the right or role, otherwise default.
///
/// For high risk the second person always stays, even if someone with "manage" has set a shorter chain on the role:
/// otherwise the four-eyes principle could be switched off for exactly the most sensitive rights.
pub fn chain_for(custom: &[String], risk: Risk, has_owner: bool) -> Vec<Step> {
    let custom = parse(custom);
    let mut chain = if custom.is_empty() { default_chain(risk, has_owner) } else { custom };
    if risk == Risk::High && !chain.contains(&Step::Second) {
        chain.push(Step::Area);
        chain.push(Step::Second);
        chain = Step::ALL.into_iter().filter(|step| chain.contains(step)).collect();
    }
    chain
}

// ---------------------------------------------------------------- Who decides

#[derive(Clone, Debug, Deserialize)]
pub struct ApprovalRec {
    pub actor: i64,
    #[serde(rename = "for")]
    pub for_account: Option<i64>,
    pub name: String,
    pub for_name: String,
    pub steps: Vec<String>,
}

impl ApprovalRec {
    pub fn label(&self) -> String {
        if self.for_name.is_empty() {
            self.name.clone()
        } else {
            format!("{} (in Vertretung für {})", self.name, self.for_name)
        }
    }
}

/// What is needed to decide on a request.
#[derive(Clone, Debug)]
pub struct RequestCtx {
    pub area_id: i64,
    pub area_name: String,
    pub person_id: i64,
    pub person_account: Option<i64>,
    pub requested_by: Option<i64>,
    pub manager_account: Option<i64>,
    pub manager_name: String,
    pub owner_account: Option<i64>,
    pub owner_name: String,
    pub chain: Vec<Step>,
    pub approvals: Vec<ApprovalRec>,
}

/// A capacity in which someone can decide: as themselves or as a deputy.
#[derive(Clone, Debug)]
pub struct Identity {
    pub account_id: i64,
    pub name: String,
    pub person_id: Option<i64>,
    pub levels: HashMap<i64, Level>,
    pub delegated: bool,
}

impl Identity {
    fn manages(&self, area: i64) -> bool {
        self.levels.get(&area).copied().unwrap_or_default().can_manage()
    }
}

impl RequestCtx {
    pub fn done(&self) -> Vec<Step> {
        let mut done: Vec<Step> = self.approvals.iter().flat_map(|a| parse(&a.steps)).collect();
        done.dedup();
        done
    }

    pub fn open(&self) -> Vec<Step> {
        let done = self.done();
        self.chain.iter().copied().filter(|step| !done.contains(step)).collect()
    }

    /// Who gives the "managers" or "owner" step; `None` means manage in area as a fallback.
    /// Replaced is whoever is missing, cannot see the area, submitted the request or is affected themselves.
    pub fn effective(&self, account: Option<i64>) -> Option<i64> {
        account.filter(|id| Some(*id) != self.requested_by && Some(*id) != self.person_account)
    }

    pub fn complete(&self) -> bool {
        self.open().is_empty()
    }

    /// Accounts already involved (clicked or were deputised for).
    fn involved(&self) -> Vec<i64> {
        self.approvals.iter().flat_map(|a| std::iter::once(a.actor).chain(a.for_account)).collect()
    }

    /// Open steps this identity would fulfil.
    pub fn steps_for(&self, ident: &Identity, actor_id: i64) -> Vec<Step> {
        let involved = self.involved();
        let excluded = Some(ident.account_id) == self.requested_by
            || Some(actor_id) == self.requested_by
            || ident.person_id == Some(self.person_id)
            || Some(actor_id) == self.person_account
            || involved.contains(&ident.account_id)
            || involved.contains(&actor_id);
        if excluded {
            return Vec::new();
        }
        let open = self.open();
        let manages = ident.manages(self.area_id);
        let mut steps = Vec::new();
        for step in &open {
            let ok = match step {
                Step::Area => manages,
                // The second person only comes once "manage in area" has been fulfilled by someone else.
                Step::Second => manages && !open.contains(&Step::Area),
                Step::Manager => match self.effective(self.manager_account) {
                    Some(account) => ident.account_id == account,
                    None => manages,
                },
                Step::Owner => match self.effective(self.owner_account) {
                    Some(account) => ident.account_id == account,
                    None => manages,
                },
            };
            if ok {
                steps.push(*step);
            }
        }
        steps
    }

    fn step_label(&self, step: Step) -> String {
        match step {
            Step::Area => format!("Verwalten in {}", self.area_name),
            Step::Second => "zweite Person mit Verwalten".to_string(),
            Step::Manager => match self.effective(self.manager_account) {
                Some(_) if !self.manager_name.is_empty() => format!("Vorgesetzte: {}", self.manager_name),
                Some(_) => "Vorgesetzte".to_string(),
                None => format!("Vorgesetzte (ersatzweise Verwalten in {})", self.area_name),
            },
            Step::Owner => match self.effective(self.owner_account) {
                Some(_) => format!("Owner: {}", self.owner_name),
                None if self.owner_name.is_empty() => {
                    format!("Owner (keiner, ersatzweise Verwalten in {})", self.area_name)
                }
                None if self.owner_account.is_some() => {
                    format!(
                        "Owner {} (hat beantragt oder ist betroffen, ersatzweise Verwalten in {})",
                        self.owner_name, self.area_name
                    )
                }
                None => format!(
                    "Owner {} (sieht den Bereich nicht, ersatzweise Verwalten in {})",
                    self.owner_name, self.area_name
                ),
            },
        }
    }

    /// `mine`: the steps an approval by the account asking would complete.
    pub fn step_views(&self, mine: &[Step]) -> Vec<StepView> {
        self.chain
            .iter()
            .map(|step| StepView {
                step: *step,
                label: self.step_label(*step),
                done_by: self
                    .approvals
                    .iter()
                    .find(|a| parse(&a.steps).contains(step))
                    .map(ApprovalRec::label)
                    .unwrap_or_default(),
                mine: mine.contains(step),
            })
            .collect()
    }

    pub fn waiting_for(&self) -> String {
        let open = self.open();
        if open.is_empty() {
            return String::new();
        }
        open.iter().map(|step| self.step_label(*step)).collect::<Vec<_>>().join(", ")
    }
}

/// The logged-in account and all accounts it currently deputises for.
pub struct Acting {
    pub actor_id: i64,
    pub ids: Vec<Identity>,
}

impl Acting {
    pub async fn load(pool: &PgPool, viewer: &Viewer) -> Result<Self, sqlx::Error> {
        let mut ids = vec![Identity {
            account_id: viewer.account.id,
            name: viewer.account.display_name.clone(),
            person_id: viewer.account.person_id,
            levels: viewer.levels.clone(),
            delegated: false,
        }];
        let delegators: Vec<(i64, String, Option<i64>, bool)> = sqlx::query_as(
            "SELECT a.id, a.display_name, a.person_id, a.is_admin FROM delegations d JOIN accounts a ON a.id = d.account_id
             WHERE d.delegate_id = $1 AND a.active AND current_date BETWEEN d.starts AND d.ends
             ORDER BY a.display_name",
        )
        .bind(viewer.account.id)
        .fetch_all(pool)
        .await?;
        for (account_id, name, person_id, is_admin) in delegators {
            ids.push(Identity {
                account_id,
                name,
                person_id,
                levels: access::levels_for(pool, account_id, is_admin && !crate::db::admin_off()).await?,
                delegated: true,
            });
        }
        Ok(Self { actor_id: viewer.account.id, ids })
    }

    /// First identity that can approve something, with its steps.
    pub fn choose(&self, ctx: &RequestCtx) -> Option<(&Identity, Vec<Step>)> {
        self.ids.iter().find_map(|ident| {
            let steps = ctx.steps_for(ident, self.actor_id);
            (!steps.is_empty()).then_some((ident, steps))
        })
    }
}

// ---------------------------------------------------------------- Loading and recipients

/// SQL fragments for managers and owner of a request `r` with person `p` and catalogue `c` / role `ro`.
pub const CTX_COLUMNS: &str = "(SELECT pa.id FROM accounts pa WHERE pa.person_id = r.person_id) AS person_account,
        (SELECT ma.id FROM accounts ma WHERE ma.person_id = p.manager_id AND ma.active AND bt_account_sees(ma.id, p.area_id)) AS manager_account,
        COALESCE((SELECT mp.name FROM persons mp WHERE mp.id = p.manager_id), '') AS manager_name,
        (SELECT oa.id FROM accounts oa WHERE oa.id = COALESCE(c.owner_id, ro.owner_id) AND oa.active
                AND bt_account_sees(oa.id, p.area_id)) AS owner_account,
        COALESCE((SELECT oa.display_name FROM accounts oa WHERE oa.id = COALESCE(c.owner_id, ro.owner_id)), '') AS owner_name,
        r.chain,
        COALESCE((SELECT json_agg(json_build_object('actor', x.account_id, 'for', x.for_account, 'name', x.name,
                  'for_name', x.for_name, 'steps', x.steps) ORDER BY x.at)
                  FROM request_approvals x WHERE x.request_id = r.id), '[]')::text AS approvals_json";

pub fn parse_approvals(json: &str) -> Vec<ApprovalRec> {
    serde_json::from_str(json).unwrap_or_default()
}

#[derive(sqlx::FromRow)]
struct CtxRow {
    area_id: i64,
    area_name: String,
    person_id: i64,
    requested_by: Option<i64>,
    person_account: Option<i64>,
    manager_account: Option<i64>,
    manager_name: String,
    owner_account: Option<i64>,
    owner_name: String,
    chain: Vec<String>,
    approvals_json: String,
}

/// Loads the context of a request (for reminders and notifications).
pub async fn load_ctx(conn: &mut PgConnection, id: i64) -> Result<Option<RequestCtx>, sqlx::Error> {
    let row: Option<CtxRow> = sqlx::query_as(&format!(
        "SELECT p.area_id, a.name AS area_name, r.person_id, r.requested_by, {CTX_COLUMNS}
         FROM requests r JOIN persons p ON p.id = r.person_id JOIN areas a ON a.id = p.area_id
         LEFT JOIN catalog c ON c.id = r.catalog_id LEFT JOIN roles ro ON ro.id = r.role_id
         WHERE r.id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|row| RequestCtx {
        area_id: row.area_id,
        area_name: row.area_name,
        person_id: row.person_id,
        person_account: row.person_account,
        requested_by: row.requested_by,
        manager_account: row.manager_account,
        manager_name: row.manager_name,
        owner_account: row.owner_account,
        owner_name: row.owner_name,
        chain: parse(&row.chain),
        approvals: parse_approvals(&row.approvals_json),
    }))
}

/// Accounts with "manage" in the area (own assignment or group). If there are none, the administrators.
pub async fn area_managers(conn: &mut PgConnection, area_id: i64) -> Result<Vec<i64>, sqlx::Error> {
    let managers: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT a.id FROM accounts a
         WHERE a.active AND EXISTS (
             SELECT 1 FROM area_grants g WHERE g.level = 3 AND g.area_id = ANY (bt_area_path($1))
               AND (g.account_id = a.id OR g.group_id IN (SELECT m.group_id FROM group_members m WHERE m.account_id = a.id)))",
    )
    .bind(area_id)
    .fetch_all(&mut *conn)
    .await?;
    if !managers.is_empty() {
        return Ok(managers);
    }
    admins(conn).await
}

pub async fn admins(conn: &mut PgConnection) -> Result<Vec<i64>, sqlx::Error> {
    sqlx::query_scalar("SELECT id FROM accounts WHERE is_admin AND active").fetch_all(conn).await
}

/// Everyone who could fulfil an open step, including their deputies.
pub async fn recipients(conn: &mut PgConnection, ctx: &RequestCtx) -> Result<Vec<i64>, sqlx::Error> {
    let open = ctx.open();
    let mut ids: Vec<i64> = Vec::new();
    let mut need_area = open.iter().any(|s| matches!(s, Step::Area | Step::Second));
    if open.contains(&Step::Manager) {
        match ctx.effective(ctx.manager_account) {
            Some(account) => ids.push(account),
            None => need_area = true,
        }
    }
    if open.contains(&Step::Owner) {
        match ctx.effective(ctx.owner_account) {
            Some(account) => ids.push(account),
            None => need_area = true,
        }
    }
    if need_area {
        ids.extend(area_managers(conn, ctx.area_id).await?);
    }
    let delegates: Vec<i64> = sqlx::query_scalar(
        "SELECT delegate_id FROM delegations WHERE account_id = ANY ($1) AND current_date BETWEEN starts AND ends",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    ids.extend(delegates);
    let involved = ctx.involved();
    ids.retain(|id| Some(*id) != ctx.requested_by && Some(*id) != ctx.person_account && !involved.contains(id));
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_prefill_needs_another_step() {
        assert!(team_prefill(&[Step::Manager, Step::Owner]));
        assert!(team_prefill(&[Step::Area, Step::Manager]));
        assert!(!team_prefill(&[Step::Manager]));
        assert!(!team_prefill(&[Step::Area, Step::Owner, Step::Second]));
        assert!(!team_prefill(&[]));
    }

    #[test]
    fn high_risk_keeps_the_second_person() {
        let short = vec!["manager".to_string()];
        let chain = chain_for(&short, Risk::High, false);
        assert!(
            chain.contains(&Step::Second) && chain.contains(&Step::Area) && chain.contains(&Step::Manager),
            "{chain:?}"
        );
        assert_eq!(chain_for(&short, Risk::Medium, false), vec![Step::Manager]);
        assert_eq!(chain_for(&[], Risk::High, true), vec![Step::Area, Step::Owner, Step::Second]);
    }

    fn ctx(chain: Vec<Step>, owner: Option<i64>, manager: Option<i64>) -> RequestCtx {
        RequestCtx {
            area_id: 1,
            area_name: "Vertrieb".into(),
            person_id: 50,
            person_account: Some(5),
            requested_by: Some(9),
            manager_account: manager,
            manager_name: "Chefin".into(),
            owner_account: owner,
            owner_name: "Owner".into(),
            chain,
            approvals: Vec::new(),
        }
    }

    fn ident(id: i64, manages: bool, person: Option<i64>) -> Identity {
        let mut levels = HashMap::new();
        if manages {
            levels.insert(1, Level::Manage);
        }
        Identity { account_id: id, name: format!("K{id}"), person_id: person, levels, delegated: false }
    }

    #[test]
    fn default_chains() {
        assert_eq!(default_chain(Risk::Low, false), vec![Step::Area]);
        assert_eq!(default_chain(Risk::Medium, true), vec![Step::Area, Step::Owner]);
        assert_eq!(default_chain(Risk::High, true), vec![Step::Area, Step::Owner, Step::Second]);
        assert!(check(&[Step::Second]).is_err());
        assert_eq!(check(&[Step::Owner, Step::Manager]).unwrap(), vec![Step::Manager, Step::Owner]);
    }

    #[test]
    fn steps_show_what_the_own_approval_completes() {
        let mine = |c: &RequestCtx, who: &Identity| -> Vec<bool> {
            c.step_views(&c.steps_for(who, who.account_id)).iter().map(|s| s.mine).collect()
        };
        // Without an owner, managing the area stands in: one approval completes both steps.
        let c = ctx(vec![Step::Area, Step::Owner, Step::Second], None, None);
        assert_eq!(mine(&c, &ident(7, true, None)), [true, true, false]);
        // The owner may approve before the area does: then the later step is theirs, not the first open one.
        let c = ctx(vec![Step::Area, Step::Owner], Some(3), None);
        assert_eq!(mine(&c, &ident(3, false, None)), [false, true]);
        assert_eq!(mine(&c, &ident(8, false, None)), [false, false]);
    }

    #[test]
    fn nobody_decides_alone_or_for_themselves() {
        let c = ctx(vec![Step::Area, Step::Second], None, None);
        assert!(c.steps_for(&ident(9, true, None), 9).is_empty(), "requester");
        assert!(c.steps_for(&ident(5, true, Some(50)), 5).is_empty(), "the person themselves");
        assert_eq!(
            c.steps_for(&ident(7, true, None), 7),
            vec![Step::Area],
            "area first, not second person at the same time"
        );
    }

    #[test]
    fn owner_and_area_by_one_person_but_second_needs_another() {
        let mut c = ctx(vec![Step::Area, Step::Owner, Step::Second], Some(7), None);
        assert_eq!(c.steps_for(&ident(7, true, None), 7), vec![Step::Area, Step::Owner]);
        c.approvals.push(ApprovalRec {
            actor: 7,
            for_account: None,
            name: "K7".into(),
            for_name: String::new(),
            steps: vec!["area".into(), "owner".into()],
        });
        assert!(c.steps_for(&ident(7, true, None), 7).is_empty(), "already involved");
        assert_eq!(c.steps_for(&ident(8, true, None), 8), vec![Step::Second]);
        assert!(c.steps_for(&ident(3, false, None), 3).is_empty(), "without manage");
    }

    #[test]
    fn missing_manager_falls_back_to_area() {
        let c = ctx(vec![Step::Manager], None, None);
        assert_eq!(c.steps_for(&ident(7, true, None), 7), vec![Step::Manager]);
        let linked = ctx(vec![Step::Manager], None, Some(4));
        assert!(linked.steps_for(&ident(7, true, None), 7).is_empty());
        assert_eq!(linked.steps_for(&ident(4, false, None), 4), vec![Step::Manager]);
    }

    #[test]
    fn owner_who_is_affected_is_replaced() {
        let c = ctx(vec![Step::Area, Step::Owner], Some(9), None);
        assert_eq!(
            c.steps_for(&ident(7, true, None), 7),
            vec![Step::Area, Step::Owner],
            "owner requested it themselves"
        );
        let mine = ctx(vec![Step::Owner], Some(5), None);
        assert_eq!(mine.steps_for(&ident(7, true, None), 7), vec![Step::Owner], "owner is the person themselves");
    }

    #[test]
    fn delegate_counts_for_both() {
        let mut c = ctx(vec![Step::Area, Step::Second], None, None);
        c.approvals.push(ApprovalRec {
            actor: 3,
            for_account: Some(7),
            name: "K3".into(),
            for_name: "K7".into(),
            steps: vec!["area".into()],
        });
        assert!(c.steps_for(&ident(7, true, None), 7).is_empty(), "deputised account is involved");
        assert!(c.steps_for(&ident(8, true, None), 3).is_empty(), "whoever clicked is involved");
        assert_eq!(c.steps_for(&ident(8, true, None), 8), vec![Step::Second]);
    }
}
