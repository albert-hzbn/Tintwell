//! What each setting means, in words and with its picture.

use calculation::{
    draw::{self, Shown},
    task::Task,
};
use extension::form::Details;

use super::{
    algorithm,
    effort::{meters, sizes},
    is_near, precision,
};
use crate::settings::{Setup, moments};

pub fn details(setup: &Setup, id: &str) -> Details {
    let number = |tag: &str, otherwise: f64| setup.number(tag, otherwise);
    let limit = number("EDIFF", 1e-4);
    let most = number("NELM", 60.);
    let zone = |axis| draw::zone(&setup.crystal, &setup.points, axis);
    let speed = match algorithm(setup).as_str() {
        "Fast" | "VeryFast" => 0.5,
        "All" => 0.26,
        _ => 0.34,
    };
    let (title, text, shown): (&str, &[&str], Shown) = match id {
        "structure" => (
            "Structure",
            &[
                "VASP reads the cell and the atoms from a file called POSCAR. There is none in this folder, but \
                 there are other files with a structure.",
                "Choose one, and a POSCAR gets made from it, with the atoms of each element next to each other. \
                 The suggestions then fit your material. Nothing is saved before you say so.",
            ],
            zone(None),
        ),
        "quality" => (
            "Quality",
            &[
                "Three settings decide how exact the result is: how fine the waves are, how many k-points there \
                 are, and when it stops. This sets all of them so that none is much better than the others.",
                "Start with a quick test to see that everything works. Use the normal quality for results, and \
                 the precise one to check that they do not change any more.",
            ],
            draw::cutoff(setup.cutoff()),
        ),
        "spacing" => (
            "K-point spacing",
            &[
                "Electrons in a crystal are waves that go on from cell to cell. Each k-point is one direction and \
                 length of such a wave. All of them together fill the Brillouin zone, and VASP takes the average \
                 of the points that you choose.",
                "Metals need many points, as their levels go from full to empty within the zone. Large cells \
                 need few, because their zone is small. Twice as many in each direction take eight times as long.",
            ],
            zone(None),
        ),
        "k1" | "k2" | "k3" => (
            "K-points along an edge",
            &[
                "The arrow shows the direction. A long edge of the cell is a short one of the zone, so it needs \
                 fewer points.",
                "Where there is only empty space, as above a surface or around a molecule, one point is enough.",
            ],
            zone(id.as_bytes().get(1).map(|digit| (digit - b'1') as usize)),
        ),
        "center" => (
            "Grid type",
            &[
                "Γ is the middle of the zone. With an even number of points, the grid of Monkhorst and Pack goes \
                 around it, and otherwise both are the same.",
                "A grid at Γ always fits the symmetry of the lattice. If you are not sure, take it.",
            ],
            zone(None),
        ),
        "line" => (
            "Points per line",
            &[
                "For the bands, VASP does not need an even grid. It goes along lines between special places of \
                 the zone, and gives the energies there.",
                "The lines were chosen for the lattice in your POSCAR, as it is written there. If it is not the \
                 smallest cell, bands look folded.",
            ],
            zone(None),
        ),
        "own-points" => (
            "K-points",
            &["This file has points that were chosen by hand, and it stays as it is."],
            zone(None),
        ),
        "ENCUT" => (
            "Energy cutoff",
            &[
                "VASP makes every orbital of smooth waves. The cutoff says how short they may be. Near the \
                 atoms, orbitals change quickly, and only short waves can follow that.",
                "Too low: energies, forces and above all the size of the cell are wrong. Higher: always better, \
                 but slower. Each POTCAR says what its element needs (ENMAX). 1.3 times the largest is a good \
                 choice, and needed when the cell changes.",
                "Compare energies only if they have the same cutoff.",
            ],
            draw::cutoff(setup.cutoff()),
        ),
        "PREC" => (
            "Precision",
            &[
                "The density of the electrons is kept on a grid in space. With “Accurate” it is so dense that \
                 nothing gets lost, which gives better forces.",
            ],
            draw::grid(setup.cutoff(), if precision(setup) == "Accurate" { 2. } else { 1.5 }),
        ),
        "EDIFF" => (
            "Electronic convergence",
            &[
                "The electrons make a field, and the field moves the electrons. VASP goes around until both fit. \
                 It is done when the energy changes less than this limit.",
                "Each power of ten takes a few more steps. Forces need a smaller limit than energies.",
            ],
            draw::rounds(limit, most, speed),
        ),
        "NELM" => (
            "Max. electronic steps",
            &[
                "If the electrons do not find their place, this stops them. It costs nothing if they are done \
                 before.",
                "When a calculation always gets here, the result is no good. Try another algorithm or \
                 more smearing, and look at the structure, instead of only allowing more steps.",
            ],
            draw::rounds(limit, most, speed),
        ),
        "ALGO" => (
            "Electronic algorithm",
            &[
                "“Normal” is careful and nearly always works. “Fast” starts like it and then takes a short cut. \
                 “All” changes all orbitals together, which helps for materials with a gap and for hard cases. \
                 “Damped” does that slowly, for metals with HSE06.",
                "All lead to the same energy if they get there.",
            ],
            draw::ways_to_the_electrons(&algorithm(setup).to_ascii_lowercase()),
        ),
        "LREAL" => (
            "Real-space projection",
            &[
                "Near each atom, VASP has to add what the smooth waves leave out. It can do that exactly with all \
                 waves, or only in a ball around each atom.",
                "The ball is faster for more than about 30 atoms, with a small error. For few atoms, stay exact.",
            ],
            draw::projection(setup.crystal.atoms(), is_near(setup) != Some(false)),
        ),
        "ISMEAR" | "SIGMA" => (
            if id == "SIGMA" { "Smearing width" } else { "Smearing" },
            &[
                "Electrons fill the levels from below. In a metal there are levels right at the edge, and a tiny \
                 change makes them jump between full and empty. Smearing softens that edge.",
                "Gaussian with 0.05 eV is safe for everything. Methfessel-Paxton gives good forces in \
                 metals, but nonsense if there is a gap. Tetrahedra give exact energies and states, but wrong \
                 forces in metals.",
                "A wide smearing converges faster with few k-points. If it is too wide, the energy is wrong: in \
                 OUTCAR, “entropy T*S” should be less than 0.001 eV for each atom.",
            ],
            draw::levels(number("ISMEAR", 1.) as i32, number("SIGMA", 0.2)),
        ),
        "ISPIN" => (
            "Magnetic",
            &[
                "Every electron has a spin, up or down. Without this, both kinds are the same everywhere, which is \
                 right for most materials and takes half the time.",
                "Iron, cobalt, nickel, many oxides of metals, and molecules with an odd number of electrons need \
                 it.",
            ],
            draw::spins(setup.has_spins()),
        ),
        "MAGMOM" | "order" => (
            "Starting moments",
            &[
                "This is a first guess of how strong a magnet each atom is, and which way it points. VASP then \
                 finds the nearest state that is stable, not always the best one.",
                "Start with more than you expect: small moments often vanish. To find out which order is real, try \
                 each and compare the energies.",
            ],
            draw::moments(
                &setup.crystal,
                &moments(setup.incar.get("MAGMOM").unwrap_or_default()).unwrap_or_default(),
            ),
        ),
        "functional" => (
            "Functional",
            &[
                "Nobody knows the exact rule for how electrons avoid each other. Each functional is another good \
                 guess.",
                "PBE is the usual one. Its cells are about 1 % too large and its gaps too small. PBEsol gives \
                 better cells of solids. r²SCAN is better at most things and somewhat slower. HSE06 gives good \
                 gaps, but takes 10 to 100 times as long.",
            ],
            draw::functional(setup.functional()),
        ),
        "IVDW" => (
            "Van der Waals correction",
            &[
                "Atoms attract each other weakly, even when no bond is between them. PBE does not know that.",
                "Switch it on for layers such as graphite, for molecules in crystals or on surfaces. D3-BJ is a \
                 good choice.",
            ],
            draw::layers(number("IVDW", 0.) != 0.),
        ),
        "LDAU" | "LDAUU" => (
            "Hubbard U",
            &[
                "PBE spreads d and f electrons over too many atoms. U makes it expensive for two of them to be at \
                 one atom, so levels become clearly full or empty, and a gap opens.",
                "The right size depends on the element and on its neighbors. Take it from work on similar \
                 materials. Here all d and f metals get the same one: give each its own in LDAUU in the text.",
            ],
            draw::hubbard(setup.hubbard().unwrap_or(0.)),
        ),
        "IBRION" | "POTIM" | "NSW" if setup.task() != Task::Heat => (
            match id {
                "IBRION" => "Relaxation method",
                "POTIM" => "Step size",
                _ => "Max. ionic steps",
            },
            &[
                "The forces show each atom the way down, like a ball on a hill. Conjugate gradient tries a step and then \
                 goes to the lowest place on that line. Quasi-Newton learns from the steps before, but gets lost if \
                 it starts far away. Damped rolls and slows down.",
                "The size of a step matters for Quasi-Newton and Damped: with small ones it takes forever, \
                 and with large ones it jumps over the lowest place.",
                "If it stops because of the most steps, copy CONTCAR to POSCAR and start again.",
            ],
            draw::downhill(setup.way(), number("POTIM", 0.5), number("NSW", 0.)),
        ),
        "NSW" | "POTIM" => (
            if id == "NSW" { "Number of steps" } else { "Time step" },
            &[
                "Atoms swing about once in 100 fs, and hydrogen in 10 fs. A step has to be much shorter: 1 to 2 \
                 fs, or 0.5 fs with hydrogen. If it is too long, the atoms get hotter and fly apart.",
                "The number of steps times their length is the time that you see. Several thousand steps are \
                 needed to say something about the average.",
            ],
            draw::downhill(0, number("POTIM", 0.5), number("NSW", 0.)),
        ),
        "ISIF" => (
            "What may change",
            &[
                "Relax only the atoms for surfaces, molecules and defects, where the cell is given. Let everything \
                 change to find the best cell of a crystal.",
                "Do not let the cell change if there is empty space in it: that would shrink. Start a changed \
                 cell once more from CONTCAR, as its waves were chosen for the old one.",
            ],
            draw::freedom(setup.freedom()),
        ),
        "EDIFFG" => (
            "Force convergence",
            &[
                "At the best place there is no force on an atom. This says how small they have to be. -0.02 is \
                 good for most, and vibrations need -0.001.",
                "With a number above 0, the change of the energy counts instead, which often stops too early.",
            ],
            draw::forces(match number("EDIFFG", 10. * limit) {
                force if force < 0. => force,
                _ => 0.05,
            }),
        ),
        "TEBEG" => (
            "Temperature",
            &[
                "The hotter it is, the further the atoms move from their places. The square of the distance grows \
                 with the temperature.",
                "Small cells have large swings in temperature. That is normal, and only the average counts.",
            ],
            draw::heat(number("TEBEG", 0.)),
        ),
        "LORBIT" => (
            "Projected states",
            &[
                "VASP then also says to which atom and shell each level belongs, in PROCAR and DOSCAR. It costs \
               nearly nothing.",
            ],
            draw::shells(number("LORBIT", 0.) >= 10.),
        ),
        "NEDOS" => (
            "Energy points",
            &[
                "The states are given at so many energies. With few, sharp peaks get lost or too low. More cost \
               nearly nothing.",
            ],
            draw::sampled_states(number("NEDOS", 301.)),
        ),
        "LWAVE" | "LCHARG" => {
            let sizes = sizes(setup);
            let on = ["LWAVE", "LCHARG"].map(|tag| setup.incar.is_on(tag).unwrap_or(true));
            let text: &[&str] = if id == "LWAVE" {
                &[
                    "WAVECAR has all orbitals. The next calculation starts faster with it, but it is often the \
                   largest file.",
                ]
            } else {
                &[
                    "CHGCAR has the density of the electrons, which can be drawn. A band structure needs the one \
                   from a calculation of the energy.",
                ]
            };
            let title = if id == "LWAVE" { "Wavefunctions" } else { "Charge density" };
            (title, text, draw::files(["WAVECAR", "CHGCAR"], sizes, (id == "LCHARG") as usize, on))
        }
        "KPAR" | "NCORE" => (
            "Parallel run",
            &[
                "Many cores can share the work in two ways. Groups for k-points hardly have to talk to each \
                 other, so they help most, but each group needs its own memory. Within a group, several cores can \
                 work on one band.",
                "These do not change the result. KPAR should divide the number of k-points and of cores.",
            ],
            draw::cores(number("KPAR", 1.), number("NCORE", 1.)),
        ),
        _ => (
            "What to calculate",
            match setup.task() {
                Task::Relax => &[
                    "The atoms move until there are no forces on them. The cell stays as it is.",
                    "This is the first thing to do with most structures. The result is in CONTCAR.",
                ],
                Task::Cell => &[
                    "The atoms move, and the cell changes its size and shape until there is no pressure.",
                    "Use it for crystals, not for surfaces or molecules. The result is in CONTCAR.",
                ],
                Task::Energy => &[
                    "Only the electrons are worked out, for the places that the atoms have. Relax them before.",
                    "It also gives the density (CHGCAR) that a band structure needs.",
                ],
                Task::Dos => &[
                    "Says how many levels there are at each energy, on a finer grid of k-points. The empty part, \
                     if there is one, is the gap.",
                    "Relax the structure before.",
                ],
                Task::Bands => &[
                    "Follows the energies of the electrons along lines through the zone. It shows the gap and how \
                     easily electrons move.",
                    "This is a second step: calculate the energy first, with the same settings, and copy its \
                     CHGCAR here.",
                ],
                Task::Heat => &[
                    "The atoms move as they do at a temperature, step by step. It shows whether something is \
                     stable, melts or reacts.",
                    "XDATCAR has all steps. The structure viewer plays them.",
                ],
            },
            draw::task(setup.task(), number("TEBEG", 0.), number("NEDOS", 301.)),
        ),
    };
    Details {
        title: title.into(),
        paragraphs: text.iter().map(|text| text.to_string()).collect(),
        pictures: shown.pictures,
        stays: shown.stays,
        caption: shown.caption,
        meters: meters(setup),
    }
}
