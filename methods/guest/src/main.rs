//! Logos Names guest program. All logic lives in `names_core` so it can be
//! unit-tested on the host; this binary only wires it to the LEZ runtime.
//! `receive` decodes the message itself: a registry `Message`, or the token
//! program's `StateReply` to a private payment's `ReadState`.

lee_core::actor_entrypoint!(raw names_core::receive);
