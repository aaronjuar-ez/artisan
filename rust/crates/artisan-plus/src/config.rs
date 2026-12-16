//! Service URLs, connection tuning and cache names, ported from `plus/config.py`.
//!
//! Only the constants are ported. The runtime variables (`app_window`, `token`,
//! `nickname`, `account_nr`, `connected`) live in [`crate::connection`] and
//! [`crate::account`] as explicit state.

/// Name under which credentials are stored in the OS keychain. Do not rename: it
/// is the key existing installs use to find their stored password.
pub const APP_NAME: &str = "artisan.plus";
/// File extension of Artisan profiles.
pub const PROFILE_EXT: &str = "alog";
/// Profile key holding the roast UUID. Sent as `roast_id` in sync records.
pub const UUID_TAG: &str = "roastUUID";
/// Profile key holding the schedule item UUID. Sent as `s_item_id`.
pub const SCHEDULE_UUID_TAG: &str = "scheduleID";
/// Profile key holding the schedule date. Sent as `s_item_date`.
pub const SCHEDULE_DATE_TAG: &str = "scheduleDate";

// Service URLs (cloud setup; the local setup in config.py is commented out there).

/// Base URL of the JSON API.
pub const API_BASE_URL: &str = "https://artisan.plus/api/v1";
/// Base URL of the web application.
pub const WEB_BASE_URL: &str = "https://artisan.plus";
/// Shop front page.
pub const SHOP_BASE_URL: &str = "https://buy.artisan.plus/";
/// Registration page.
pub const REGISTER_URL: &str = "https://artisan.plus/register";
/// Password reset page.
pub const RESET_PASSWD_URL: &str = "https://artisan.plus/resetPassword";
/// Login endpoint (POST email and password).
pub const AUTH_URL: &str = "https://artisan.plus/api/v1/accounts/users/authenticate";
/// Stock (coffees, blends, schedule) endpoint.
pub const STOCK_URL: &str = "https://artisan.plus/api/v1/acoffees";
/// Roast record endpoint.
pub const ROAST_URL: &str = "https://artisan.plus/api/v1/aroast";
/// Schedule lock endpoint.
pub const LOCK_SCHEDULE_URL: &str = "https://artisan.plus/api/v1/aschedule/lock";
/// Notifications endpoint.
pub const NOTIFICATIONS_URL: &str = "https://artisan.plus/api/v1/notifications";

// Connection configuration

/// Certificates are always verified.
pub const VERIFY_SSL: bool = true;
/// Connect timeout in seconds.
pub const CONNECT_TIMEOUT: u64 = 6;
/// Initial read timeout in seconds.
pub const READ_TIMEOUT: u64 = 12;
/// Read timeout in seconds after a timeout.
pub const READ_TIMEOUT_MAX: u64 = 30;
/// Minimum password length.
pub const MIN_PASSWD_LEN: usize = 4;
/// Minimum login (email) length.
pub const MIN_LOGIN_LEN: usize = 6;
/// Whether request bodies are gzip compressed when large enough.
pub const COMPRESS_POSTS: bool = true;
/// Bodies larger than this many bytes (before compression) are gzip compressed.
pub const POST_COMPRESSION_THRESHOLD: usize = 500;

// Authentication configuration

/// Logins are refused this many days after the subscription expired.
pub const EXPIRED_SUBSCRIPTION_MAX_DAYS: i64 = 90;

// Cache and queue parameters

/// Expiry in seconds for full stock updates (expensive).
pub const STOCK_CACHE_EXPIRATION: u64 = 35;
/// Expiry in seconds for schedule re-checks. Must be smaller than
/// [`STOCK_CACHE_EXPIRATION`].
pub const SCHEDULE_CACHE_EXPIRATION: u64 = 5;
/// Seconds to wait before the queue starts working.
pub const QUEUE_START_DELAY: u64 = 5;
/// Delay between queue tasks in seconds.
pub const QUEUE_TASK_DELAY: f64 = 2.0;
/// Retries after the first attempt. Each item gets `QUEUE_RETRIES + 1` attempts.
pub const QUEUE_RETRIES: u32 = 2;
/// Seconds between retries.
pub const QUEUE_RETRY_DELAY: u64 = 30;
/// Seconds after `modified_at` at which a queued item is discarded. Zero means never.
pub const QUEUE_DISCARD_AFTER: u64 = 3 * 24 * 60 * 60;
/// Seconds to wait when putting an item into the queue (unused by the SQL queue).
pub const QUEUE_PUT_TIMEOUT: f64 = 0.5;

// Cache file names (AppData)

/// Stock cache file.
pub const STOCK_CACHE: &str = "cache";
/// Completed roasts cache file.
pub const COMPLETED_ROASTS_CACHE: &str = "completed";
/// Prepared scheduled items cache file.
pub const PREPARED_ITEMS_CACHE: &str = "prepared";
/// Hidden scheduled items cache file.
pub const HIDDEN_ITEMS_CACHE: &str = "hidden";
/// UUID to local profile path register.
pub const UUID_CACHE: &str = "uuids";
/// Account ID to local account number register.
pub const ACCOUNT_CACHE: &str = "account";
/// Sync register base name (suffixed with the account number when non-zero).
pub const SYNC_CACHE: &str = "sync";
/// Outbox queue base name.
pub const OUTBOX_CACHE: &str = "outbox";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_urls_are_https_and_nested() {
        for url in [
            AUTH_URL, STOCK_URL, ROAST_URL, LOCK_SCHEDULE_URL, NOTIFICATIONS_URL,
            REGISTER_URL, RESET_PASSWD_URL, SHOP_BASE_URL,
        ] {
            assert!(url.starts_with("https://"), "{url}");
        }
        assert!(AUTH_URL.starts_with(API_BASE_URL));
        assert!(STOCK_URL.starts_with(API_BASE_URL));
        assert!(ROAST_URL.starts_with(API_BASE_URL));
        assert!(LOCK_SCHEDULE_URL.starts_with(API_BASE_URL));
        assert!(NOTIFICATIONS_URL.starts_with(API_BASE_URL));
        assert!(REGISTER_URL.starts_with(WEB_BASE_URL));
        assert!(RESET_PASSWD_URL.starts_with(WEB_BASE_URL));
        assert!(AUTH_URL.ends_with("/accounts/users/authenticate"));
        assert!(ROAST_URL.ends_with("/aroast"));
        assert!(LOCK_SCHEDULE_URL.ends_with("/aschedule/lock"));
    }

    #[test]
    fn connection_values_match_python() {
        assert!(std::hint::black_box(VERIFY_SSL));
        assert_eq!(CONNECT_TIMEOUT, 6);
        assert_eq!(READ_TIMEOUT, 12);
        assert_eq!(READ_TIMEOUT_MAX, 30);
        assert_eq!(MIN_PASSWD_LEN, 4);
        assert_eq!(MIN_LOGIN_LEN, 6);
        assert!(std::hint::black_box(COMPRESS_POSTS));
        assert_eq!(POST_COMPRESSION_THRESHOLD, 500);
        assert_eq!(EXPIRED_SUBSCRIPTION_MAX_DAYS, 90);
    }

    #[test]
    fn cache_and_queue_values_match_python() {
        assert_eq!(STOCK_CACHE_EXPIRATION, 35);
        assert_eq!(SCHEDULE_CACHE_EXPIRATION, 5);
        assert!(std::hint::black_box(STOCK_CACHE_EXPIRATION) > SCHEDULE_CACHE_EXPIRATION);
        assert_eq!(QUEUE_START_DELAY, 5);
        assert_eq!(QUEUE_TASK_DELAY, 2.0);
        assert_eq!(QUEUE_RETRIES, 2);
        assert_eq!(QUEUE_RETRY_DELAY, 30);
        assert_eq!(QUEUE_DISCARD_AFTER, 259_200);
        assert_eq!(QUEUE_PUT_TIMEOUT, 0.5);
    }

    #[test]
    fn tags_and_cache_names_match_python() {
        assert_eq!(APP_NAME, "artisan.plus");
        assert_eq!(PROFILE_EXT, "alog");
        assert_eq!(UUID_TAG, "roastUUID");
        assert_eq!(SCHEDULE_UUID_TAG, "scheduleID");
        assert_eq!(SCHEDULE_DATE_TAG, "scheduleDate");
        assert_eq!(STOCK_CACHE, "cache");
        assert_eq!(COMPLETED_ROASTS_CACHE, "completed");
        assert_eq!(PREPARED_ITEMS_CACHE, "prepared");
        assert_eq!(HIDDEN_ITEMS_CACHE, "hidden");
        assert_eq!(UUID_CACHE, "uuids");
        assert_eq!(ACCOUNT_CACHE, "account");
        assert_eq!(SYNC_CACHE, "sync");
        assert_eq!(OUTBOX_CACHE, "outbox");
    }
}
