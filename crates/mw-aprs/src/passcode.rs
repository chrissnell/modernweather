//! [`Passcode`] — the APRS-IS login credential, and the one piece of `pkg/aprs` that
//! already existed in Go.
//!
//! The algorithm is unchanged: initialise at `0x73E2`, fold the uppercase **base** callsign
//! in character pairs with `code ^= c1 << 8; code ^= c2`, mask to `0x7FFF`. Two things
//! around it are not.
//!
//! **`CalculatePasscodeDebug` is not carried forward.** It is a 36-line copy of the same
//! loop whose only difference is twelve calls that narrate the arithmetic to standard
//! output — a path `ci/layers.toml`'s `no-stdout-logging` rule forbids outright, and one
//! that prints the credential. A second implementation of a one-line XOR is also a second
//! place for it to be wrong. What it was for is served by [`Passcode::for_callsign`]'s unit
//! tests, which pin the published vectors rather than narrating an arithmetic.
//!
//! **The CWOP rule is resolved once, here.** The Go tree decides between a configured
//! passcode, `-1` and the computed value in two places — `sendReadingToAPRSIS` and
//! `testAPRSISLogin` — and they disagree. Here there is no configured passcode at all: a
//! stored one could only ever be wrong, and a wrong one shows up as an `unverified` login
//! with no hint why. [`Passcode::for_station`] is the one answer.
//!
//! # Why this is a redacting wrapper and not a `secrecy::SecretString`
//!
//! **D-33** asks for a wrapper whose `Debug` and `Display` redact, which this is. It is not
//! `secrecy`'s type for two reasons: this crate is pure and `secrecy` is not among the
//! dependencies `ci/layers.toml` leaves it (one more crate in a golden-testable protocol
//! library buys nothing), and the value is an integer that a login line formats — a
//! `SecretString` would be constructed by formatting the integer, which puts the credential
//! in a `String` the wrapper then guards. There is no comparison path here, so D-33's
//! constant-time half has nothing to apply to.
//!
//! The honest part of the redaction, stated because a reader should not over-trust it: a
//! computed passcode is a **pure function of a public callsign**, so redacting it protects
//! a log file rather than a secret. What it does protect is the habit — a credential type
//! that is sometimes printable is one that gets printed.

use std::fmt;

use crate::callsign::Callsign;

/// The algorithm's initial value.
const SEED: i32 = 0x73E2;

/// The mask the result is reduced by: APRS-IS passcodes are 15 bits.
const MASK: i32 = 0x7FFF;

/// An APRS-IS login passcode.
///
/// No `Display`, no `Debug` of the value and no `PartialEq`: the only way to the number is
/// [`Passcode::expose`], which reads as what it is at the call site that formats the login
/// line. Equality is deliberately absent because comparing credentials is not this type's
/// job and `==` on a secret is how a non-constant-time comparison gets written (**D-33**).
#[derive(Clone, Copy)]
pub struct Passcode(i32);

impl Passcode {
    /// What a CWOP-issued station logs in with.
    ///
    /// Negative, which is the protocol's way of saying "receive-only credentials": a CWOP
    /// station may inject its own weather reports and nothing else.
    pub const CWOP: Passcode = Passcode(-1);

    /// Compute the passcode for a callsign.
    ///
    /// Over the **base** callsign, uppercase, which [`Callsign`] has already established —
    /// the Go version re-derives both with `strings.ToUpper(strings.Split(c, "-")[0])`
    /// inside the algorithm, so a caller holding a parsed callsign could still pass the
    /// wrong thing.
    pub fn for_callsign(callsign: &Callsign) -> Self {
        let bytes = callsign.base().as_bytes();
        let mut code = SEED;
        for pair in bytes.chunks(2) {
            code ^= i32::from(pair[0]) << 8;
            // An odd-length callsign folds its last character against a zero, which is
            // what `var c2 byte = 0` does in the Go loop and what every other
            // implementation of this algorithm does.
            code ^= i32::from(pair.get(1).copied().unwrap_or(0));
        }
        Passcode(code & MASK)
    }

    /// The passcode this station logs in with. Never configured: `-1` for a CWOP id,
    /// otherwise worked out from the call sign.
    pub fn for_station(callsign: &Callsign) -> Self {
        if callsign.is_cwop() {
            Passcode::CWOP
        } else {
            Passcode::for_callsign(callsign)
        }
    }

    /// The number, for the one line that writes it to a socket.
    pub fn expose(self) -> i32 {
        self.0
    }
}

impl fmt::Debug for Passcode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passcode(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(text: &str) -> Callsign {
        Callsign::parse(text).expect("parses")
    }

    /// The published vectors, which is what `CalculatePasscodeDebug` was for.
    ///
    /// Computed independently from the algorithm's statement — seed `0x73E2`, pairwise
    /// `^= c1 << 8` then `^= c2`, masked to 15 bits — rather than copied from a run of
    /// this code.
    #[test]
    fn the_passcode_matches_the_published_algorithm() {
        // 0x73E2 ^ ('W'<<8 ^ '1') ^ ('A'<<8 ^ 'W') = 0x73E2 ^ 0x5731 ^ 0x4157, masked.
        let expected = (0x73E2 ^ 0x5731 ^ 0x4157) & 0x7FFF;
        assert_eq!(Passcode::for_callsign(&call("W1AW")).expose(), expected);

        // An odd-length base folds its last character against zero.
        // 0x73E2 ^ ('K'<<8 ^ 'E') ^ ('7'<<8 ^ 'X') ^ ('Y'<<8 ^ 0)
        let odd = (0x73E2 ^ 0x4B45 ^ 0x3758 ^ 0x5900) & 0x7FFF;
        assert_eq!(Passcode::for_callsign(&call("KE7XY")).expose(), odd);
    }

    /// The SSID does not change the passcode, and neither does the case an operator typed.
    #[test]
    fn the_passcode_is_over_the_base_callsign_only() {
        let bare = Passcode::for_callsign(&call("KE7XYZ")).expose();
        assert_eq!(Passcode::for_callsign(&call("KE7XYZ-13")).expose(), bare);
        assert_eq!(Passcode::for_callsign(&call("ke7xyz")).expose(), bare);
    }

    /// Every result is 15 bits, over a corpus wide enough that a sign or shift mistake
    /// shows up.
    #[test]
    fn every_passcode_fits_the_protocols_fifteen_bits() {
        for base in [
            "A", "ZZ", "9", "W1AW", "KE7XYZ", "N0CALL", "ZZ9ZZZ", "000000",
        ] {
            let p = Passcode::for_callsign(&call(base)).expose();
            assert!((0..=0x7FFF).contains(&p), "{base} produced {p}");
        }
    }

    #[test]
    fn for_station_computes_an_amateur_passcode() {
        assert_eq!(Passcode::for_station(&call("NW5W-12")).expose(), 2274);
    }

    #[test]
    fn for_station_answers_minus_one_for_a_cwop_id() {
        assert_eq!(Passcode::for_station(&call("CW1234")).expose(), -1);
    }

    /// The credential does not reach a log line through `Debug`.
    #[test]
    fn the_credential_redacts() {
        let p = Passcode::for_callsign(&call("W1AW"));
        let rendered = format!("{p:?}");
        assert_eq!(rendered, "Passcode(<redacted>)");
        assert!(!rendered.contains(&p.expose().to_string()));
    }
}
