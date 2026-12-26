//! Validates the restore tests of AWS Backup: how much a restored copy of the
//! database lost (RPO), how long it took to get it back (RTO), and whether it
//! is sound.

pub mod checks;
pub mod measure;
