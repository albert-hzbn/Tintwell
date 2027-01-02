//! What each setting means, in words and with its picture.

use calculation::{
    draw::{self, COLD, Shown},
    task::Task,
};
use extension::form::Details;

use super::{attraction, effort::sizes, index_of};
use crate::settings::{FORCE, RY, Setup, TIME};

fn levels(setup: &Setup) -> Shown {
    let width = (setup.number("degauss", 0.) * RY).max(1e-3);
    let way = setup.filling();
    let shown = |way| draw::levels(way, width);
    match way.as_str() {
        "fixed" => {
            shown(-5).with("Each level is full or empty, and all k-points have the same number of full ones.")
        }
        "mp" => shown(1),
        "cold" => shown(COLD),
        "fd" => shown(-1),
        way if way.starts_with("tetrahedra") => shown(-5),
        _ => shown(0),
    }
}

pub fn details(setup: &Setup, id: &str) -> Details {
    let number = |key: &str, otherwise: f64| setup.number(key, otherwise);
    let points = setup.points();
    let zone = |axis| draw::zone(&setup.crystal, &points, axis);
    let rounds = || {
        // Less mixing takes longer, and too much makes it go back and forth.
        let beta = number("mixing_beta", 0.7).clamp(0.02, 1.);
        let speed = if beta > 0.75 { 0.34 * (1. - (beta - 0.75) * 2.5) } else { 0.1 + 0.24 * beta / 0.7 };
        draw::rounds(number("conv_thr", 1e-6) * RY, number("electron_maxstep", 100.), speed)
    };
    let is_hot = setup.task() == Task::Heat;
    // The fields of one kind of atoms share their words.
    let topic = ["file-", "start-", "hubbard-"].into_iter().find(|start| index_of(id, start).is_some());
    let (title, text, shown): (&str, &[&str], Shown) = match topic.unwrap_or(id) {
        "structure" => (
            "Structure",
            &[
                "The input has the cell and the atoms in it. At first they are silicon, which only stands in for \
                 your material.",
                "Choose a file, and they are taken from it. The suggestions then fit your material. Nothing is \
                 saved before you say so.",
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
            draw::cutoff(setup.cutoff() * RY),
        ),
        "pseudo_dir" | "file-" => (
            "Pseudopotentials",
            &[
                "Near an atom, the orbitals change so quickly that waves can hardly follow. A pseudopotential \
                 makes them smooth there, and hides the inner electrons, which take no part in bonds.",
                "Each kind of atom needs one file, and all have to be made for the same functional. Good sets \
                 are the SSSP library and the PseudoDojo. PAW is the most exact kind, and norm-conserving ones \
                 are the simplest, but need higher cutoffs.",
                "The file says which cutoffs it needs. The suggestions follow the one that needs the most.",
            ],
            draw::smooth(),
        ),
        "spacing" => (
            "K-point grid",
            &[
                "Electrons in a crystal are waves that go on from cell to cell. Each k-point is one direction and \
                 length of such a wave. All of them together fill the Brillouin zone, and pw.x takes the average \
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
        "shift" => (
            "Grid position",
            &[
                "The grid can have a point at Γ, the middle of the zone, or go around it by half a step. A \
                 shifted one is sometimes as good with fewer points.",
                "A grid at Γ always fits the symmetry of the lattice. If you are not sure, take it.",
            ],
            zone(None),
        ),
        "line" => (
            "Points per line",
            &[
                "For the bands, pw.x does not need an even grid. It goes along lines between special places of \
                 the zone, and gives the energies there.",
                "The lines were chosen for the lattice in this input, as it is written there. If it is not the \
                 smallest cell, bands look folded.",
            ],
            zone(None),
        ),
        "own-points" => (
            "K-points",
            &["This input has points that were chosen by hand, and they stay as they are."],
            zone(None),
        ),
        "ecutwfc" => (
            "Energy cutoff",
            &[
                "pw.x makes every orbital of smooth waves. The cutoff says how short they may be. Near the \
                 atoms, orbitals change quickly, and only short waves can follow that.",
                "Too low: energies, forces and above all the size of the cell are wrong. Higher: always better, \
                 but slower. It depends on the pseudopotentials, and many of them say what they need.",
                "1 Ry is 13.6 eV. Compare energies only if they have the same cutoff.",
            ],
            draw::cutoff(setup.cutoff() * RY),
        ),
        "ecutrho" => (
            "Density cutoff",
            &[
                "The density of the electrons is the square of the orbitals, so its waves are twice as short. That \
                 is a cutoff of 4 times the one for the orbitals.",
                "Ultrasoft and PAW pseudopotentials add sharp parts near the atoms, which need 8 to 12 times as \
                 much. If it is too low, forces and pressure are wrong.",
            ],
            draw::grid(
                setup.cutoff() * RY,
                (setup.density_cutoff() / setup.cutoff()).clamp(0.25, 36.).sqrt(),
            ),
        ),
        "conv_thr" => (
            "Electronic convergence",
            &[
                "The electrons make a field, and the field moves the electrons. pw.x goes around until both fit. \
                 It is done when the energy is this near to its end.",
                "Each power of ten takes a few more steps. Forces need a smaller limit than energies.",
            ],
            rounds(),
        ),
        "electron_maxstep" => (
            "Max. electronic steps",
            &[
                "If the electrons do not find their place, this stops them. It costs nothing if they are done \
                 before.",
                "When a calculation always gets here, the result is no good. Take less mixing or more smearing, \
                 and look at the structure, instead of only allowing more steps.",
            ],
            rounds(),
        ),
        "mixing_beta" => (
            "Mixing",
            &[
                "After each step, only a part of the new density is taken, and the rest stays as it was. That \
                 keeps the electrons from going back and forth.",
                "0.7 is good for most. If it does not converge, as in large metals, surfaces and magnets, try 0.3 \
                 or 0.1. The result is the same.",
            ],
            rounds(),
        ),
        "diagonalization" => (
            "Electronic algorithm",
            &[
                "This finds the orbitals for a given field. Davidson is fast and nearly always works. Conjugate \
                 gradient is slower, needs less memory, and helps if Davidson fails.",
                "All lead to the same energy if they get there.",
            ],
            rounds(),
        ),
        "filling" | "degauss" => (
            if id == "degauss" { "Smearing width" } else { "Occupations" },
            &[
                "Electrons fill the levels from below. In a metal there are levels right at the edge, and a tiny \
                 change makes them jump between full and empty. Smearing softens that edge.",
                "Gaussian with 0.004 Ry is safe for everything. Cold smearing with 0.02 Ry gives good energies \
                 and forces in metals. Fixed is only for materials with a gap. Tetrahedra give the most exact \
                 states.",
                "A wide smearing converges faster with few k-points. If it is too wide, the energy is wrong: in \
                 the output, “smearing contrib.” should be less than 0.0001 Ry for each atom.",
            ],
            levels(setup),
        ),
        "nbnd" => (
            "Bands",
            &[
                "Each band holds two electrons in each cell. pw.x works out the full ones, and only as many empty \
                 ones as it is told to.",
                "To see the gap and what is above it, there have to be some empty ones. The more there are, the \
                 longer it takes.",
            ],
            draw::task(Task::Bands, 0., 301.),
        ),
        "nspin" => (
            "Magnetic",
            &[
                "Every electron has a spin, up or down. Without this, both kinds are the same everywhere, which is \
                 right for most materials and takes half the time.",
                "Iron, cobalt, nickel, many oxides of metals, and molecules with an odd number of electrons need \
                 it.",
            ],
            draw::spins(setup.has_spins()),
        ),
        "start-" => (
            "Start of the magnetism",
            &[
                "This is a first guess of how strong a magnet each kind of atom is, as a part of its electrons, \
                 and which way it points. pw.x then finds the nearest state that is stable, not always the best \
                 one.",
                "All atoms of a kind start the same way. For an antiferromagnet, choose “Alternating” above, which \
                 makes two kinds of the same element.",
            ],
            draw::moments(&setup.crystal, &setup.moments()),
        ),
        "order" => (
            "Starting order",
            &[
                "In a ferromagnet, such as iron, all atoms point the same way. In an antiferromagnet, such as NiO, \
                 neighbors point against each other.",
                "pw.x gives all atoms of a kind the same start. So “Alternating” makes two kinds of the same \
                 element, such as Ni1 and Ni2, and gives every second atom in the list to the other one. If \
                 another order is meant, change the names of the atoms in the text.",
                "To find out which order is real, try each and compare the energies.",
            ],
            draw::moments(&setup.crystal, &setup.moments()),
        ),
        "lspinorb" => (
            "Spin-orbit coupling",
            &[
                "Near a heavy nucleus, electrons are so fast that their spin feels the way they go around. That splits \
                 levels, and lets a magnet prefer a direction.",
                "It matters for the bands of heavy elements, for topological materials and for which way a magnet \
                 points. Light elements hardly change.",
                "It needs fully relativistic pseudopotentials, which are chosen by themselves if the folder has \
                 them, and about four times as long.",
            ],
            draw::orbit(setup.has_orbit()),
        ),
        "mixing" => (
            "If it does not converge",
            &[
                "After each step, only a part of the new density is taken. In magnets, surfaces and large metals, the \
                 charge can slosh from side to side and never rest.",
                "First look at the structure and at the smearing, which are often to blame. Then take less of the new \
                 density. That is slower, but the result is the same.",
                "“Gentle” takes 0.3 and allows 200 steps, and “Very gentle” takes 0.1 and allows 300. These are common \
                 advice.",
            ],
            rounds(),
        ),
        "mixing_mode" => (
            "Kind of mixing",
            &[
                "Plain mixing treats all places the same. Thomas-Fermi knows that electrons of a metal screen each \
                 other, and the local one that they do not in empty space.",
                "Try the local one for surfaces and for cells with very different parts. The result is the same.",
            ],
            rounds(),
        ),
        "tot_charge" => (
            "Charge",
            &[
                "Takes electrons away or adds some, as in an ion or a charged defect.",
                "Each cell repeats forever, so pw.x spreads the opposite charge evenly. Energies then depend on the \
                 size of the cell, and need a correction before they are compared.",
            ],
            draw::charge(number("tot_charge", 0.)),
        ),
        "dipole" => (
            "Dipole correction",
            &[
                "A layer with two different sides has a plus and a minus side. Its copies above and below feel \
                 that, which is not real.",
                "This adds a field that cancels it, with its jump in the middle of the empty space. Switch it on for \
                 surfaces with molecules on one side, and if you want the work function. It is not needed if both \
                 sides are the same.",
            ],
            draw::dipole(setup.has_dipole()),
        ),
        "restart_mode" | "hours" => (
            "Long runs",
            &[
                "Large computers stop a program after some hours, and what was not saved is lost. With a limit, pw.x \
                 saves everything and stops by itself. Take a bit less than you are allowed to use.",
                "Then choose “Go on” and start it again, with the same name and folder. It continues where it was. \
                 For a new calculation, start from the beginning.",
            ],
            draw::files(["Orbitals", "Density"], sizes(setup), 0, [true; 2])
                .with("About how large the files get that are kept to go on with. Each line is a hundred times more."),
        ),
        "tprnfor" | "tstress" => (
            if id == "tprnfor" { "Forces" } else { "Pressure" },
            &[
                "The forces say where each atom wants to go, and the pressure whether the cell wants to grow or \
                 shrink. If both are near zero, the structure is relaxed.",
                "They take little time, but the pressure needs a high cutoff.",
            ],
            draw::forces(number("forc_conv_thr", 1e-3) * FORCE),
        ),
        "functional" => (
            "Functional",
            &[
                "Nobody knows the exact rule for how electrons avoid each other. Each functional is another good \
                 guess.",
                "PBE is the usual one. Its cells are about 1 % too large and its gaps too small. PBEsol gives \
                 better cells of solids, best with pseudopotentials that were made for it. HSE06 gives good gaps, \
                 but takes 10 to 100 times as long.",
            ],
            draw::functional(&match setup.functional().as_str() {
                "files" => setup.files_functional().unwrap_or("pbe").to_ascii_lowercase(),
                other => other.to_owned(),
            }),
        ),
        "vdw" => (
            "Van der Waals correction",
            &[
                "Atoms attract each other weakly, even when no bond is between them. PBE does not know that.",
                "Switch it on for layers such as graphite, for molecules in crystals or on surfaces. D3-BJ is a \
                 good choice.",
            ],
            draw::layers(attraction(setup) != "none"),
        ),
        "hubbard-" => (
            "Hubbard U",
            &[
                "PBE spreads d and f electrons over too many atoms. U makes it expensive for two of them to be at \
                 one atom, so levels become clearly full or empty, and a gap opens.",
                "The right size depends on the element and on its neighbors. Take it from work on similar \
                 materials, or calculate it with hp.x. This writes the card HUBBARD, which needs version 7.1 or \
                 newer.",
            ],
            draw::hubbard(index_of(id, "hubbard-").map_or(0., |index| setup.hubbard(index))),
        ),
        "assume_isolated" => (
            "Around the layer",
            &[
                "A calculation always repeats the cell, also across the empty space. A layer with a charge or \
                 with two different sides then feels its copies.",
                "“As a single layer” cuts that off. The empty space has to be along c, and at least as thick as \
                 the layer.",
            ],
            zone(Some(2)).with("The Brillouin zone. The arrow points along the empty space."),
        ),
        "ion_dynamics" | "nstep" if !is_hot => (
            if id == "nstep" { "Max. ionic steps" } else { "Relaxation method" },
            &[
                "The forces show each atom the way down, like a ball on a hill. BFGS learns from the steps before, \
                 and is the fastest for most. Damped and FIRE roll and slow down, which takes longer, but gets \
                 there from far away.",
                "If it stops because of the most steps, take the last structure from the output and start again.",
            ],
            draw::downhill(
                if setup.word("ion_dynamics").starts_with(['d', 'f']) { 3 } else { 1 },
                0.5,
                number("nstep", 50.),
            ),
        ),
        "nstep" | "dt" => (
            if id == "nstep" { "Number of steps" } else { "Time step" },
            &[
                "Atoms swing about once in 100 fs, and hydrogen in 10 fs. A step has to be much shorter: 1 to 2 \
                 fs, or 0.5 fs with hydrogen. If it is too long, the atoms get hotter and fly apart.",
                "pw.x counts in units of 0.0484 fs, so 20 are about 1 fs. The number of steps times their length is \
                 the time that you see. Several thousand steps are needed to say something about the average.",
            ],
            draw::downhill(0, number("dt", 20.) * TIME, number("nstep", 50.)),
        ),
        "cell_dofree" | "press" => (
            if id == "press" { "Pressure" } else { "What of the cell may change" },
            &[
                "The cell changes until it has the pressure that you give. 10 kbar are 1 GPa.",
                "Do not let the cell change along empty space: that would shrink. Start a changed cell once \
                 more from the end, as its waves were chosen for the old one.",
            ],
            draw::freedom(match setup.word("cell_dofree").as_str() {
                "volume" => 8,
                "" | "all" | "ibrav" => 3,
                _ => 4,
            }),
        ),
        "forc_conv_thr" | "etot_conv_thr" => (
            if id == "forc_conv_thr" { "Force convergence" } else { "Energy convergence" },
            &[
                "At the best place there is no force on an atom. This says how small they have to be. 0.001 \
                 Ry/bohr is good for most, and vibrations need 0.0001 or less.",
                "It is done when both the forces and the change of the energy are small enough. The electronic \
                 convergence has to be much smaller than that of the energy.",
            ],
            draw::forces(number("forc_conv_thr", 1e-3) * FORCE),
        ),
        "tempw" | "ion_temperature" => (
            if id == "tempw" { "Temperature" } else { "Thermostat" },
            &[
                "The hotter it is, the further the atoms move from their places. The square of the distance grows \
                 with the temperature.",
                "A thermostat gives and takes heat, so that the average stays. Stochastic rescaling is a good \
                 choice. Small cells have large swings in temperature, which is normal.",
            ],
            draw::heat(number("tempw", 300.)),
        ),
        "prefix" | "outdir" | "disk_io" => {
            let on = !matches!(setup.word("disk_io").as_str(), "none" | "nowf");
            let names = ["Orbitals", "Density"];
            (
                "Output files",
                &[
                    "pw.x puts its results into the folder, as NAME.save. The next step of the same material, such \
                     as the bands, dos.x or pp.x, finds them there.",
                    "Two calculations at the same time need different names or folders, or they overwrite each \
                     other.",
                ],
                draw::files(names, sizes(setup), 0, [on; 2]),
            )
        }
        _ => (
            "What to calculate",
            match setup.task() {
                Task::Relax => &[
                    "The atoms move until there are no forces on them. The cell stays as it is.",
                    "This is the first thing to do with most structures. The result is at the end of the output, \
                     and the structure viewer shows it.",
                ],
                Task::Cell => &[
                    "The atoms move, and the cell changes its size and shape until there is no pressure.",
                    "Use it for crystals, not for surfaces or molecules. The result is at the end of the output.",
                ],
                Task::Energy => &[
                    "Only the electrons are worked out, for the places that the atoms have. Relax them before.",
                    "It also gives the density that the states and a band structure need.",
                ],
                Task::Dos => &[
                    "Works out the levels on a finer grid of k-points. The empty part, if there is one, is the \
                     gap.",
                    "This is a second step: calculate the energy first. Afterwards, dos.x makes the curve, and \
                     projwfc.x says which atoms it belongs to.",
                ],
                Task::Bands => &[
                    "Follows the energies of the electrons along lines through the zone. It shows the gap and how \
                     easily electrons move.",
                    "This is a second step: calculate the energy first, with the same settings. Afterwards, bands.x \
                     puts the levels in order.",
                ],
                // Other programs do these.
                Task::Vibrations | Task::Optics => &[],
                Task::Heat => &[
                    "The atoms move as they do at a temperature, step by step. It shows whether something is \
                     stable, melts or reacts.",
                    "The output has all steps. The structure viewer plays them.",
                ],
            },
            draw::task(setup.task(), number("tempw", 300.), 1501.),
        ),
    };
    Details {
        title: title.into(),
        paragraphs: text.iter().map(|text| text.to_string()).collect(),
        pictures: shown.pictures,
        stays: shown.stays,
        caption: shown.caption,
    }
}
