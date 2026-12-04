use std::net::IpAddr;

use sqlx::PgPool;

use crate::{Error, Result};

/// Wrong passwords allowed for one name from one network in 15 minutes.
const PER_NAME: i64 = 5;
/// Wrong passwords allowed from one network in an hour, for any name.
const PER_NETWORK: i64 = 50;

/// Counts a login attempt, or refuses it if there have been too many.
///
/// Call this before checking the password. Otherwise, many guesses sent at once
/// would all be checked before any of them was counted.
pub(crate) async fn start(db: &PgPool, name: &str, address: IpAddr) -> Result<()> {
    let network = network(address);
    sqlx::query!("DELETE FROM login_attempts WHERE attempted_at < now() - interval '1 hour'")
        .execute(db)
        .await?;
    let id = sqlx::query_scalar!(
        "INSERT INTO login_attempts (name, network) VALUES (left(lower($1), 100), $2) RETURNING id",
        name,
        network
    )
    .fetch_one(db)
    .await?;
    let attempts = sqlx::query!(
        r#"SELECT count(*) AS "network!",
            count(*) FILTER (
                WHERE name = left(lower($1), 100) AND attempted_at > now() - interval '15 minutes'
            ) AS "name!"
        FROM login_attempts WHERE network = $2"#,
        name,
        network
    )
    .fetch_one(db)
    .await?;
    if attempts.name > PER_NAME || attempts.network > PER_NETWORK {
        // Refused attempts do not count, so trying again does not extend the wait.
        sqlx::query!("DELETE FROM login_attempts WHERE id = $1", id)
            .execute(db)
            .await?;
        return Err(Error::TooManyAttempts);
    }
    Ok(())
}

/// Forgets the attempts for a name after a correct password.
pub(crate) async fn clear(db: &PgPool, name: &str, address: IpAddr) -> Result<()> {
    sqlx::query!(
        "DELETE FROM login_attempts WHERE name = left(lower($1), 100) AND network = $2",
        name,
        network(address)
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Who counts as one when limiting what someone can do.
///
/// One customer usually controls a whole /64 of IPv6 addresses, so those count
/// as one.
pub fn network(address: IpAddr) -> String {
    match address.to_canonical() {
        IpAddr::V4(address) => address.to_string(),
        IpAddr::V6(address) => {
            let [a, b, c, d, ..] = address.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_of_one_customer_count_together() {
        let network = |address: &str| network(address.parse().unwrap());
        assert_eq!(network("2001:db8:1:2::1"), network("2001:db8:1:2:ffff::9"));
        assert_ne!(network("2001:db8:1:2::1"), network("2001:db8:1:3::1"));
        assert_eq!(network("::ffff:192.0.2.1"), network("192.0.2.1"));
        assert_ne!(network("192.0.2.1"), network("192.0.2.2"));
    }
}
