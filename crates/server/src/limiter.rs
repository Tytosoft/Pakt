//! Throttling of failed attempts, in the database: also applies when several instances of the service run.

use std::net::IpAddr;

use sqlx::PgPool;

/// At most 5 failed attempts per account (or purpose) and 25 per network in 15 minutes.
const MAX_PER_KEY: i64 = 5;
const MAX_PER_IP: i64 = 25;
/// Password login: 5 per account and network, 50 per account in total. That way nobody can lock out an
/// account from outside with a few failed attempts, while distributed guessing is still throttled.
const LOGIN_PER_ACCOUNT_AND_NET: i64 = 5;
const LOGIN_PER_ACCOUNT: i64 = 50;

/// Network of an address: for IPv4 the address itself, for IPv6 the /64 (a connection has many addresses there).
fn net(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => v4.to_string(),
            None => {
                let s = v6.segments();
                format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
            }
        },
    }
}

fn keys(name: &str, ip: IpAddr) -> (String, String) {
    (format!("k:{name}"), format!("ip:{}", net(ip)))
}

/// Keys of the password login in their own namespace: a user name like "mfa:7" must not fill the
/// counters of other purposes (second factor, password change, confirmation).
fn login_keys(name: &str, ip: IpAddr) -> (String, String, String) {
    (format!("ln:{name}|{}", net(ip)), format!("l:{name}"), format!("ip:{}", net(ip)))
}

/// A recorded attempt. It already counts as a failed attempt before the secret is checked: that way
/// even many concurrent requests cannot get past the limit (check first, then record would let through
/// all that arrive before the first record). On success or an error that was not a guess,
/// `forget` removes the entry again.
#[must_use]
pub struct Attempt {
    keys: Vec<String>,
    at: String,
}

impl Attempt {
    pub async fn forget(self, pool: &PgPool) -> Result<(), sqlx::Error> {
        forget(pool, &self.keys, &self.at).await
    }
}

async fn forget(pool: &PgPool, keys: &[String], at: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE key = ANY ($1) AND at = $2::timestamptz")
        .bind(keys)
        .bind(at)
        .execute(pool)
        .await?;
    Ok(())
}

/// Records the attempt under all keys and counts afterwards (including itself). If a counter is over
/// its limit, the entry is removed again (rejected attempts do not extend the lockout) and
/// `None` is returned. Allowed attempts stay until they are removed; every later one
/// therefore sees them, even with concurrent requests.
async fn reserve(pool: &PgPool, limits: &[(String, i64)]) -> Result<Option<Attempt>, sqlx::Error> {
    let keys: Vec<String> = limits.iter().map(|(key, _)| key.clone()).collect();
    let at: String =
        sqlx::query_scalar("INSERT INTO login_failures (key) SELECT unnest($1::text[]) RETURNING at::text")
            .bind(&keys)
            .fetch_all(pool)
            .await?
            .into_iter()
            .next()
            .unwrap_or_default();
    let counts: Vec<i64> = sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM login_failures f WHERE f.key = u.key AND f.at > now() - interval '15 minutes')
         FROM unnest($1::text[]) WITH ORDINALITY AS u(key, n) ORDER BY u.n",
    )
    .bind(&keys)
    .fetch_all(pool)
    .await?;
    if counts.iter().zip(limits).any(|(count, (_, max))| count > max) {
        forget(pool, &keys, &at).await?;
        return Ok(None);
    }
    Ok(Some(Attempt { keys, at }))
}

/// Password login: `None` means locked.
pub async fn login_attempt(pool: &PgPool, name: &str, ip: IpAddr) -> Result<Option<Attempt>, sqlx::Error> {
    let (per_net, key, ip_key) = login_keys(name, ip);
    reserve(pool, &[(per_net, LOGIN_PER_ACCOUNT_AND_NET), (key, LOGIN_PER_ACCOUNT), (ip_key, MAX_PER_IP)]).await
}

/// After a successful login: reset the account's counters (all networks).
pub async fn login_clear(pool: &PgPool, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE key = $1 OR key LIKE $2")
        .bind(format!("l:{name}"))
        .bind(format!("ln:{}|%", name.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")))
        .execute(pool)
        .await?;
    Ok(())
}

/// Second factor, confirmation, passkey, setup code, agent: `None` means locked.
pub async fn attempt(pool: &PgPool, name: &str, ip: IpAddr) -> Result<Option<Attempt>, sqlx::Error> {
    let (key, ip_key) = keys(name, ip);
    reserve(pool, &[(key, MAX_PER_KEY), (ip_key, MAX_PER_IP)]).await
}

pub async fn clear(pool: &PgPool, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM login_failures WHERE key = $1").bind(format!("k:{name}")).execute(pool).await?;
    Ok(())
}

/// Only for methods without a guessable secret: passkey (signature over a challenge that is valid once),
/// setup and agent code (16 characters, about 80 bits). There the throttle limits noise, not guessing;
/// for passwords and six-digit codes use `login_attempt` or `attempt`.
pub async fn blocked(pool: &PgPool, name: &str, ip: IpAddr) -> Result<bool, sqlx::Error> {
    let (key, ip_key) = keys(name, ip);
    sqlx::query_scalar(
        "SELECT (SELECT COUNT(*) FROM login_failures WHERE key = $1 AND at > now() - interval '15 minutes') >= $2
             OR (SELECT COUNT(*) FROM login_failures WHERE key = $3 AND at > now() - interval '15 minutes') >= $4",
    )
    .bind(key)
    .bind(MAX_PER_KEY)
    .bind(ip_key)
    .bind(MAX_PER_IP)
    .fetch_one(pool)
    .await
}

/// Record a failed attempt afterwards (passkey, see `blocked`).
pub async fn fail(pool: &PgPool, name: &str, ip: IpAddr) -> Result<(), sqlx::Error> {
    let (key, ip_key) = keys(name, ip);
    sqlx::query("INSERT INTO login_failures (key) VALUES ($1), ($2)").bind(key).bind(ip_key).execute(pool).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::net;

    #[test]
    fn networks_group_ipv6_by_prefix() {
        assert_eq!(net("192.0.2.7".parse().unwrap()), "192.0.2.7");
        assert_eq!(net("2001:db8:1:2:aaaa::1".parse().unwrap()), net("2001:db8:1:2:bbbb::9".parse().unwrap()));
        assert_ne!(net("2001:db8:1:2::1".parse().unwrap()), net("2001:db8:1:3::1".parse().unwrap()));
        assert_eq!(net("::ffff:192.0.2.7".parse().unwrap()), "192.0.2.7");
    }
}
