use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use subtle::ConstantTimeEq;

const PAIRING_LIFETIME: Duration = Duration::from_secs(5 * 60);
const SESSION_LIFETIME: Duration = Duration::from_secs(30 * 60);

struct Secret([u8; 32]);

impl Secret {
    fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    fn encode(&self) -> String {
        URL_SAFE_NO_PAD.encode(self.0)
    }

    fn matches(&self, candidate: &str) -> bool {
        let mut bytes = [0; 32];
        candidate.len() == 43
            && URL_SAFE_NO_PAD.decode_slice(candidate, &mut bytes) == Ok(bytes.len())
            && bool::from(self.0.ct_eq(&bytes))
    }
}

enum SessionState {
    Awaiting {
        code: Secret,
        token: Secret,
        expires_at: Instant,
    },
    Paired {
        token: Secret,
        expires_at: Instant,
    },
}

pub(crate) struct Session(Mutex<SessionState>);

impl Session {
    pub(crate) fn new(now: Instant) -> Result<(Self, String), getrandom::Error> {
        let code = Secret::random()?;
        let token = Secret::random()?;
        let printed_code = code.encode();
        Ok((Self::awaiting(code, token, now), printed_code))
    }

    fn awaiting(code: Secret, token: Secret, now: Instant) -> Self {
        Self(Mutex::new(SessionState::Awaiting {
            code,
            token,
            expires_at: now + PAIRING_LIFETIME,
        }))
    }

    pub(crate) fn redeem(&self, candidate: &str, now: Instant) -> Option<String> {
        let mut state = self.0.lock().ok()?;
        let SessionState::Awaiting {
            code,
            token,
            expires_at,
        } = &*state
        else {
            return None;
        };
        if now >= *expires_at || !code.matches(candidate) {
            return None;
        }
        let encoded = token.encode();
        *state = SessionState::Paired {
            token: Secret(token.0),
            expires_at: now + SESSION_LIFETIME,
        };
        Some(encoded)
    }

    pub(crate) fn authorizes(&self, candidate: &str, now: Instant) -> bool {
        self.0.lock().is_ok_and(|state| {
            matches!(&*state, SessionState::Paired { token, expires_at }
                if now < *expires_at && token.matches(candidate))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_and_session_secrets_have_separate_lifetimes() {
        let now = Instant::now();
        let code = Secret([1; 32]);
        let token = Secret([2; 32]);
        let printed_code = code.encode();
        let expected_token = token.encode();
        let session = Session::awaiting(code, token, now);

        assert!(!session.authorizes(&printed_code, now));
        assert!(session.redeem("short", now).is_none());
        assert!(session.redeem(&"!".repeat(43), now).is_none());
        assert!(session.redeem(&expected_token, now).is_none());
        let pairing_expiry = now + PAIRING_LIFETIME;
        assert!(session.redeem(&printed_code, pairing_expiry).is_none());
        assert_eq!(
            session.redeem(&printed_code, now).as_deref(),
            Some(expected_token.as_str())
        );
        assert!(session.redeem(&printed_code, now).is_none());
        assert!(!session.authorizes(&printed_code, now));
        assert!(session.authorizes(&expected_token, now));
        assert!(!session.authorizes(&expected_token, now + SESSION_LIFETIME));
    }
}
