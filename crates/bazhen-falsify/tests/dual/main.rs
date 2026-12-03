//! Dual cases: each runs `scripts/falsify.ts` on a branch of a throwaway repository twice, once
//! judging the branch's Rust tests itself and once handing them to the rail's Rust half, and holds
//! both to the same verdict, ported from `scripts/falsify.medium.test.ts`. falsify signals the runs
//! it stops, and the rail judges only in a sandbox, so they run only there.

mod fixture;
mod rust_half;
mod stubs;
