//! What a listener grants a connection before the person behind it is known
//! (MEDULLA-IDENTITY-R760.44).
//!
//! A [`FrontDoor`] belongs to one listener. Each connection takes an [`Arrival`] from it, which
//! holds one of the places for connections that have not signed in, the time by which it must have
//! signed in, and the bytes one message may have until then. [`Arrival::signed_in`] gives the
//! place back and lifts the time and the byte limit.
//!
//! [`read_announced`] and [`Nesting`] hold for every message, before and after the sign-in: a
//! length a peer announces takes memory only as its bytes arrive, and a value nested in values is
//! decoded to a fixed depth.

use std::future::Future;
use std::io::{Error, ErrorKind, Result};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{timeout_at, Instant};

/// Most bytes of one message of a connection that has not signed in. The largest credential a
/// listener accepts, a signed session request in hexadecimal digits, has half of them.
pub const SIGN_IN_MESSAGE_BYTES: usize = 4 * 1024 * 1024;

/// The first memory a message gets before its bytes arrive.
const FIRST_BYTES: usize = 64 * 1024;

/// The places of one listener for connections that have not signed in.
#[derive(Clone)]
pub struct FrontDoor {
    places: Arc<Semaphore>,
    time: Duration,
}

impl FrontDoor {
    /// A door with the configured places and time.
    pub fn configured() -> Self {
        let knobs = crate::knob_config::knobs();
        Self::of(
            knobs.wire_sign_in_connections as usize,
            Duration::from_millis(knobs.wire_sign_in_timeout_ms),
        )
    }

    fn of(places: usize, time: Duration) -> Self {
        Self {
            places: Arc::new(Semaphore::new(places)),
            time,
        }
    }

    /// Let a connection in, or `None` when every place is taken; the listener then closes it.
    pub fn admit(&self) -> Option<Arrival> {
        let place = self.places.clone().try_acquire_owned().ok()?;
        Some(Arrival {
            waiting: Some((Instant::now() + self.time, Some(place))),
        })
    }
}

/// A connection and whether it has signed in.
pub struct Arrival {
    waiting: Option<(Instant, Option<OwnedSemaphorePermit>)>,
}

impl Arrival {
    /// A connection of no listener: the configured time and no place.
    pub fn alone() -> Self {
        let time = Duration::from_millis(crate::knob_config::knobs().wire_sign_in_timeout_ms);
        Self {
            waiting: Some((Instant::now() + time, None)),
        }
    }

    /// Run one step of the connection. Until it has signed in, the step ends at the latest at the
    /// time for the sign-in.
    pub async fn within<T>(&self, step: impl Future<Output = Result<T>>) -> Result<T> {
        match &self.waiting {
            Some((until, _)) => timeout_at(*until, step).await.unwrap_or_else(|_| {
                Err(Error::new(
                    ErrorKind::TimedOut,
                    "the connection has not signed in in time",
                ))
            }),
            None => step.await,
        }
    }

    /// The most bytes a message may have now, where a signed-in connection may send `usual`.
    pub fn message_bytes(&self, usual: usize) -> usize {
        match self.waiting {
            Some(_) => usual.min(SIGN_IN_MESSAGE_BYTES),
            None => usual,
        }
    }

    /// The person is known: the place is free again, and the time and the byte limit end.
    pub fn signed_in(&mut self) {
        self.waiting = None;
    }
}

/// Append the `length` bytes a peer announced to `into`. The memory grows with the bytes that have
/// arrived, never with the announcement.
pub async fn read_announced<R>(reader: &mut R, into: &mut Vec<u8>, length: usize) -> Result<()>
where
    R: AsyncRead + Unpin + ?Sized,
{
    let mut left = length;
    while left > 0 {
        let start = into.len();
        let step = left.min(start.max(FIRST_BYTES));
        into.resize(start + step, 0);
        reader.read_exact(&mut into[start..]).await?;
        left -= step;
    }
    Ok(())
}

/// How much deeper a decoder may go. Every decoder that calls itself takes one.
#[derive(Clone, Copy, Debug)]
pub struct Nesting(usize);

/// A value nested deeper than the wire admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NestedTooDeep;

impl Default for Nesting {
    /// The depth the native protocol admits.
    fn default() -> Self {
        Self(medulla_types::msgpack::DEFAULT_MAX_DEPTH)
    }
}

impl Nesting {
    /// The nesting left for the values inside this one.
    pub fn inside(self) -> std::result::Result<Self, NestedTooDeep> {
        self.0.checked_sub(1).map(Self).ok_or(NestedTooDeep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-IDENTITY-R760.44
    #[tokio::test(start_paused = true)]
    async fn a_connection_holds_its_place_until_it_signs_in_or_its_time_ends() {
        let door = FrontDoor::of(1, Duration::from_secs(5));
        let mut first = door.admit().expect("a free place");
        assert!(door.admit().is_none(), "the only place is taken");
        assert_eq!(first.message_bytes(usize::MAX), SIGN_IN_MESSAGE_BYTES);
        assert_eq!(first.message_bytes(10), 10);
        let silent = first.within(std::future::pending::<Result<()>>()).await;
        assert_eq!(silent.unwrap_err().kind(), ErrorKind::TimedOut);

        first.signed_in();
        assert_eq!(first.message_bytes(usize::MAX), usize::MAX);
        let slow = first.within(async {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Ok(7)
        });
        assert_eq!(slow.await.unwrap(), 7);
        assert!(
            door.admit().is_some(),
            "the place is free after the sign-in"
        );
    }

    // spec: MEDULLA-IDENTITY-R760.44
    #[tokio::test]
    async fn an_announced_length_takes_no_memory_before_its_bytes_arrive() {
        let mut into = Vec::new();
        let sent = [7u8; 100];
        let ended = read_announced(&mut &sent[..], &mut into, 1 << 40).await;
        assert_eq!(ended.unwrap_err().kind(), ErrorKind::UnexpectedEof);
        assert!(into.capacity() <= 2 * FIRST_BYTES, "{}", into.capacity());

        let sent: Vec<u8> = (0..300_000u32).map(|n| n as u8).collect();
        let mut into = vec![1, 2];
        read_announced(&mut &sent[..], &mut into, sent.len())
            .await
            .unwrap();
        assert_eq!(into[..2], [1, 2]);
        assert_eq!(into[2..], sent);
    }

    // spec: MEDULLA-IDENTITY-R760.44
    #[test]
    fn a_decoder_goes_as_deep_as_the_native_protocol_admits() {
        let mut left = Nesting::default();
        for _ in 0..medulla_types::msgpack::DEFAULT_MAX_DEPTH {
            left = left.inside().expect("within the depth");
        }
        assert_eq!(left.inside().unwrap_err(), NestedTooDeep);
    }
}
