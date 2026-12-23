//! Readers for structure files from AtomForge (<https://github.com/albert-hzbn/AtomForge>, commit 3bf62cb),
//! without what only AtomForge needs. Copyright (c) 2026 Albert Linda, under the MIT License, which is in
//! `LICENSE.txt` beside this folder.
#![allow(dead_code, clippy::all)]

mod cell;
pub mod cif;
mod element_tables;
pub mod elements;
mod format;
pub mod lammps;
pub mod molecular;
pub mod occupancy;
pub mod poscar;
pub mod simulation;
mod spacegroups;
mod structure;
pub mod text;
pub mod trajectory;
pub mod xyz;

pub use structure::{AtomSite, Structure};
