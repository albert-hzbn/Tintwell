//! What each setting means, in words and with its picture.

use calculation::{
    draw::{self, Shown},
    task::Task,
};
use extension::form::Details;

use super::{algorithm, effort::sizes, is_near, precision};
use crate::settings::Setup;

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
            "K-point grid",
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
            draw::moments(&setup.crystal, &setup.magnets()),
        ),
        "LSORBIT" => (
            "Spin-orbit coupling",
            &[
                "Near a heavy nucleus, electrons are so fast that their spin feels the way they go around. That splits \
                 levels, and lets a magnet prefer a direction.",
                "It matters for the bands of heavy elements, for topological materials and for which way a magnet \
                 points. Light elements hardly change.",
                "It needs the program vasp_ncl, and about four times as long. MAGMOM then has three numbers for each \
                 atom, which this form takes care of. Relax the atoms without it first.",
            ],
            draw::orbit(setup.has_orbit()),
        ),
        "functional" => (
            "Functional",
            &[
                "Nobody knows the exact rule for how electrons avoid each other. Each functional is another good \
                 guess.",
                "PBE is the usual one. Its cells are about 1 % too large and its gaps too small. PBEsol gives \
                 better cells of solids. r²SCAN is better at most things and somewhat slower. HSE06 gives good \
                 gaps, but takes 10 to 100 times as long.",
                "mBJ gives gaps nearly as good in little time, but only levels: no energies or forces. Relax the \
                 atoms with PBE first.",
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
        _ if id == "LDAU" || id.starts_with("U-") => (
            "Hubbard U",
            &[
                "PBE spreads d and f electrons over too many atoms. U makes it expensive for two of them to be at \
                 one atom, so levels become clearly full or empty, and a gap opens.",
                "The right size depends on the element and on its neighbors. Take it from work on similar \
                 materials. 4 eV is only a first guess for all of them. Compare energies only if they have the \
                 same U.",
            ],
            draw::hubbard(
                match (setup.hubbard(), id.strip_prefix("U-").and_then(|index| index.parse::<usize>().ok())) {
                    (Some(all), Some(index)) => all.get(index).copied().unwrap_or(0.),
                    (Some(all), None) => all.into_iter().fold(0., f64::max),
                    (None, _) => 0.,
                },
            ),
        ),
        "IBRION" | "POTIM" | "NFREE" | "elastic" if setup.task() == Task::Vibrations => (
            match id {
                "IBRION" => "How vibrations are found",
                "POTIM" => "How far atoms are moved",
                "NFREE" => "Steps of each atom",
                _ => "Elastic constants",
            },
            &[
                "VASP moves each atom a little and looks at the forces on all others. That says how stiff the springs \
                 between them are, and how fast they swing. OUTCAR has the frequencies, and those marked with f/i are \
                 not stable.",
                "0.015 Å to both sides is a good choice. With the symmetry, far fewer atoms have to be moved. The \
                 response gets the same without moving them.",
                "For elastic constants, VASP also bends the cell. They need a higher cutoff than usual, about 1.5 \
                 times ENMAX, and a cell that was relaxed well.",
                "This is for one cell: all copies swing the same way. Other waves need a larger cell.",
            ],
            draw::vibrations(),
        ),
        "PSTRESS" => (
            "Pressure",
            &[
                "The cell changes until it has the pressure that you give. 10 kbar are 1 GPa.",
                "With 0, it is as in air, whose pressure is far too small to matter.",
            ],
            draw::freedom(setup.freedom()),
        ),
        "mixing" => (
            "If it does not converge",
            &[
                "After each step, VASP mixes the new density with the old ones. In magnets, surfaces and large metals, \
                 the charge can slosh from side to side and never rest.",
                "First look at the structure and at the smearing, which are often to blame. Then take less of the new \
                 density. That is slower, but the result is the same.",
                "These values are common advice, and also allow 200 steps. They do nothing with the algorithms All \
                 and Damped, which do not mix.",
            ],
            draw::rounds(
                limit,
                most,
                match setup.mixing() {
                    "gentle" => 0.2,
                    "slow" => 0.1,
                    _ => speed,
                },
            ),
        ),
        "charge" => (
            "Charge",
            &[
                "Takes electrons away or adds some, as in an ion or a charged defect. VASP wants to know how many there \
                 are in all (NELECT), which this form works out from POTCAR.",
                "Each cell repeats forever, so VASP spreads the opposite charge evenly. Energies then depend on the \
                 size of the cell, and need a correction before they are compared.",
            ],
            draw::charge(setup.charge().unwrap_or(0.)),
        ),
        "dipole" => (
            "Dipole correction",
            &[
                "A layer with two different sides has a plus and a minus side. Its copies above and below feel \
                 that, which is not real.",
                "Switch it on for surfaces with molecules on one side, and if you want the work function. It is not \
                 needed if both sides are the same. If it does not converge, switch it on only at the end.",
            ],
            draw::dipole(setup.has_dipole()),
        ),
        "NBANDS" => (
            "Bands",
            &[
                "Each band holds two electrons in each cell. Light lifts electrons from full bands to empty ones, so \
                 there have to be many empty ones.",
                "Take more until the result no longer changes in the range that you need. Memory and time grow with \
                 them.",
            ],
            draw::task(Task::Bands, 0., 301.),
        ),
        "CSHIFT" => (
            "Width of the lines",
            &[
                "Each jump of an electron gives a sharp line, which is made a little wider, as it is in reality.",
                "If the curve has ripples that are not real, take more k-points or wider lines.",
            ],
            draw::light(number("CSHIFT", 0.1)),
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
        "thermostat" => (
            "Thermostat",
            &[
                "It gives and takes heat, so that the average temperature stays. Nosé-Hoover is the usual one once \
                 the temperature is right.",
                "Langevin kicks the atoms at random, which helps at the start and for crystals. Without one, the \
                 energy stays, which shows whether the time step is short enough.",
            ],
            draw::heat(number("TEBEG", 0.)),
        ),
        "TEBEG" | "TEEND" => (
            if id == "TEEND" { "Temperature at the end" } else { "Temperature" },
            &[
                "The hotter it is, the further the atoms move from their places. The square of the distance grows \
                 with the temperature.",
                "Small cells have large swings in temperature. That is normal, and only the average counts.",
                "With another temperature at the end, it goes there evenly, such as to melt something or to cool it.",
            ],
            draw::heat(number(id, number("TEBEG", 0.))),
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
        "LVHAR" => (
            "Potential",
            &[
                "LOCPOT has the potential that an electron feels at each place. Far from a surface it is flat, and \
                 its distance to the Fermi level is the work function.",
                "If the two sides of a layer differ, switch on the dipole correction too.",
            ],
            draw::dipole(setup.has_dipole()),
        ),
        "LAECHG" => (
            "Density with the inner electrons",
            &[
                "CHGCAR only has the outer electrons. Programs that divide the electrons among the atoms, as Bader \
                 did, also need the inner ones, which are in AECCAR0 and AECCAR2.",
            ],
            draw::smooth().with(
                "An example. Colored: what CHGCAR is made of. Gray: what it is really like near the nucleus.",
            ),
        ),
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
                Task::Vibrations => &[
                    "Finds how the atoms swing around their places, and how fast. It shows whether a structure is \
                     stable, and what infrared and Raman spectra may show. It can also give elastic constants.",
                    "Relax the atoms very well before, until the forces are below 0.001 eV/Å. The result is in OUTCAR.",
                ],
                Task::Optics => &[
                    "Works out how light of each energy is taken up and bent, from jumps between full and empty \
                     bands. Programs such as VASPKIT or py4vasp draw the result.",
                    "Gaps from PBE are too small, so the curve starts too early. mBJ or HSE06 are better here. \
                     Electrons and holes that hold on to each other are not part of it.",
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
    }
}
