//! Short files of each kind, as the programs write them.

use std::path::Path;

use glam::DVec3;

use atomforge::Structure;

use crate::read::read;

/// Reads a text as a file with this name.
fn open(name: &str, text: &str) -> Result<Vec<Structure>, String> {
    let folder = std::env::temp_dir().join(format!(
        "tintwell-samples-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    let read = read(&path);
    std::fs::remove_file(&path).unwrap();
    read
}

fn symbols(structure: &Structure) -> String {
    structure.atoms.iter().map(|a| a.symbol.as_str()).collect::<Vec<_>>().join(" ")
}

fn near(structure: &Structure, atom: usize, place: [f64; 3]) {
    let at = DVec3::from(structure.atoms[atom].position());
    assert!(at.distance(place.into()) < 2e-3, "{at} instead of {place:?}");
}

/// Two steps of water, whose second one is moved up by 1 Å.
fn water(name: &str, text: &str, count: usize) {
    let steps = open(name, text).unwrap_or_else(|reason| panic!("{name}: {reason}"));
    assert_eq!(steps.len(), count, "{name}");
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(symbols(step), "O H H", "{name}");
        near(step, 0, [0., 0., index as f64]);
        near(step, 1, [0.757, 0.586, index as f64]);
    }
}

#[test]
fn outputs_of_molecules() {
    let rows = |z: &str| {
        format!(
            " 1 8 0 0.000000 0.000000 {z}\n 2 1 0 0.757000 0.586000 {z}\n 3 1 0 -0.757000 0.586000 {z}\n ----\n"
        )
    };
    let head = "                         Standard orientation:                         \n ----\n Center Atomic\n Number\n ----\n";
    let gaussian =
        format!(" Entering Gaussian System, Link 0=g16\n{head}{}{head}{}", rows("0.0"), rows("1.0"));
    water("water.log", &gaussian, 2);

    let rows = |z: &str| {
        format!("  O 0.000000 0.000000 {z}\n  H 0.757000 0.586000 {z}\n  H -0.757000 0.586000 {z}\n\n")
    };
    let head = "---------------------------------\nCARTESIAN COORDINATES (ANGSTROEM)\n---------------------------------\n";
    let orca = format!("   * O   R   C   A *\n{head}{}{head}{}", rows("0.0"), rows("1.0"));
    water("water.out", &orca, 2);
    // The last step is there twice.
    water("again.out", &format!("{orca}{head}{}", rows("1.0")), 2);

    let nwchem = "Northwest Computational Chemistry Package (NWChem) 7.0\n Output coordinates in angstroms (scale by 1.889725989 to convert to a.u.)\n\n  No.  Tag  Charge  X  Y  Z\n ---- ---- ---- ---- ---- ----\n    1 O  8.0000  0.00000000  0.00000000  0.00000000\n    2 H  1.0000  0.75700000  0.58600000  0.0\n    3 H  1.0000 -0.75700000  0.58600000  0.0\n\n";
    water("nw.out", nwchem, 1);
    let qchem = "Welcome to Q-Chem\n  Standard Nuclear Orientation (Angstroms)\n    I     Atom           X                Y                Z\n ------\n    1      O       0.0000000000     0.0000000000     0.0\n    2      H       0.7570000000     0.5860000000     0.0\n    3      H      -0.7570000000     0.5860000000     0.0\n ------\n";
    water("qc.out", qchem, 1);
    let gamess = "          GAMESS VERSION = 30 JUN 2021\n COORDINATES OF ALL ATOMS ARE (ANGS)\n   ATOM   CHARGE       X              Y              Z\n ------------------------------------------------------------\n O           8.0   0.0000000000   0.0000000000   0.0\n H           1.0   0.7570000000   0.5860000000   0.0\n H           1.0  -0.7570000000   0.5860000000   0.0\n\n";
    water("gms.log", gamess, 1);
}

#[test]
fn inputs_of_molecules() {
    let rows = "O 0.0 0.0 0.0\nH 0.757 0.586 0.0\nH -0.757 0.586 0.0\n";
    water("a.inp", &format!("! B3LYP def2-SVP Opt\n%pal nprocs 4 end\n* xyz 0 1\n{rows}*\n"), 1);
    water("b.in", &format!("$molecule\n0 1\n{rows}$end\n$rem\nmethod b3lyp\n$end\n"), 1);
    water(
        "c.nw",
        &format!(
            "start w\ngeometry units angstroms\n symmetry c1\n{rows}end\nbasis\n * library 6-31g\nend\n"
        ),
        1,
    );
    water("d.gjf", &format!("%mem=1GB\n#p b3lyp/6-31g opt\n\nWater\n\n0 1\n{rows}\n"), 1);
    let gamess = " $CONTRL SCFTYP=RHF $END\n $DATA\nWater\nC1\nO 8.0 0.0 0.0 0.0\nH 1.0 0.757 0.586 0.0\nH 1.0 -0.757 0.586 0.0\n $END\n";
    water("e.inp", gamess, 1);
    let bohr = |v: f64| v / 0.529177210903;
    let (x, y) = (bohr(0.757), bohr(0.586));
    water(
        "coord",
        &format!("$coord\n 0.0 0.0 0.0 o\n {x} {y} 0.0 h\n -{x} {y} 0.0 h\n$user-defined bonds\n$end\n"),
        1,
    );
    let molden = format!(
        "[Molden Format]\n[Atoms] AU\n O 1 8 0.0 0.0 0.0\n H 2 1 {x} {y} 0.0\n H 3 1 -{x} {y} 0.0\n[GTO]\n 1 0\n"
    );
    water("f.molden", &molden, 1);
    let cube = format!(
        "Water\nDensity\n 3 0.0 0.0 0.0\n 2 1.0 0.0 0.0\n 2 0.0 1.0 0.0\n 2 0.0 0.0 1.0\n 8 8.0 0.0 0.0 0.0\n 1 1.0 {x} {y} 0.0\n 1 1.0 -{x} {y} 0.0\n 1.0 2.0\n"
    );
    water("g.cube", &cube, 1);

    // The same molecule by its distances and its angle.
    for (name, text) in [
        ("h.gjf", "#p hf/3-21g\n\nWater\n\n0 1\nO\nH 1 r\nH 1 r 2 a\n\nr=0.9573\na=104.5\n\n"),
        ("i.inp", "! HF\n* int 0 1\nO 0 0 0 0 0 0\nH 1 0 0 0.9573 0 0\nH 1 2 0 0.9573 104.5 0\n*\n"),
        ("j.in", "$molecule\n0 1\nO\nH 1 0.9573\nH 1 0.9573 2 104.5\n$end\n"),
        ("k.nw", "geometry\n zmatrix\n O\n H 1 0.9573\n H 1 0.9573 2 104.5\n end\nend\n"),
    ] {
        let steps = open(name, text).unwrap_or_else(|reason| panic!("{name}: {reason}"));
        let at: Vec<_> = steps[0].atoms.iter().map(|a| DVec3::from(a.position())).collect();
        assert_eq!(symbols(&steps[0]), "O H H", "{name}");
        assert!((at[1].distance(at[2]) - 2. * 0.9573 * 52.25f64.to_radians().sin()).abs() < 1e-6, "{name}");
    }
    assert!(open("l.inp", "! HF\n* xyzfile 0 1 water.xyz\n").unwrap_err().contains("water.xyz"));
}

const SILICON: [f64; 3] = [1.3575; 3];

/// Silicon in its cubic form with two atoms in the cell.
fn silicon(name: &str, text: &str, count: usize) -> Vec<Structure> {
    let steps = open(name, text).unwrap_or_else(|reason| panic!("{name}: {reason}"));
    assert_eq!(steps.len(), count, "{name}");
    assert_eq!(symbols(&steps[0]), "Si Si", "{name}");
    let [a, b, c] = steps[0].cell_vectors.map(DVec3::from);
    // The same place in another cell is as good.
    let back = glam::DMat3::from_cols(a, b, c).inverse();
    for (atom, place) in steps[0].atoms.iter().zip([[0.; 3], SILICON]) {
        let away = back * (DVec3::from(atom.position()) - DVec3::from(place));
        assert!((away - away.round()).abs().max_element() < 1e-3, "{name}: {:?}", atom.position());
    }
    assert!((a.cross(b).dot(c).abs() - 5.43f64.powi(3) / 4.).abs() < 0.02, "{name}");
    steps
}

#[test]
fn quantum_espresso() {
    let output = "     Program PWSCF v.7.2 starts on  1Jan2024\n     lattice parameter (alat)  =      10.2612  a.u.\n     crystal axes: (cart. coord. in units of alat)\n               a(1) = (  -0.500000   0.000000   0.500000 )\n               a(2) = (   0.000000   0.500000   0.500000 )\n               a(3) = (  -0.500000   0.500000   0.000000 )\n\n     site n.     atom                  positions (alat units)\n         1           Si  tau(   1) = (   0.0000000   0.0000000   0.0000000  )\n         2           Si  tau(   2) = (   0.2500000   0.2500000   0.2500000  )\n\n     site n.     atom                  positions (cryst. coord.)\n         1           Si  tau(   1) = (  0.0000000  0.0000000  0.0000000  )\n";
    let steps = silicon("scf.out", output, 1);
    assert!(steps[0].has_unit_cell);
    let step = "CELL_PARAMETERS (alat= 10.26120000)\n  -0.51   0.0   0.51\n   0.0   0.51   0.51\n  -0.51   0.51   0.0\n\nATOMIC_POSITIONS (crystal)\nSi            0.0000000000        0.0000000000        0.0000000000\nSi           -0.2500000000        0.7500000000       -0.2500000000    0   0   0\n\n";
    let relaxed = format!("{output}{step}Begin final coordinates\n{step}End final coordinates\n");
    let steps = silicon("vc-relax.out", &relaxed, 2);
    assert!((steps[1].cell_vectors[0][2] - 0.51 * 5.43).abs() < 1e-3);
    let input = "&control\n calculation='scf'\n/\n&system\n ibrav=2, celldm(1)=10.2612, nat=2, ntyp=1\n/\n&electrons\n/\nATOMIC_SPECIES\n Si 28.086 Si.upf\nATOMIC_POSITIONS (alat)\n Si 0.00 0.00 0.00\n Si 0.25 0.25 0.25\nK_POINTS automatic\n 4 4 4 0 0 0\n";
    silicon("si.scf.in", input, 1);
}

#[test]
fn vasp() {
    let poscar =
        "Si\n5.43\n0.0 0.5 0.5\n0.5 0.0 0.5\n0.5 0.5 0.0\nSi\n2\nDirect\n0.0 0.0 0.0\n0.25 0.25 0.25\n";
    silicon("POSCAR", poscar, 1);
    silicon("CONTCAR.relax-2", poscar, 1);
    silicon("si.vasp", poscar, 1);
    silicon("CHGCAR", &format!("{poscar}\n 2 2 2\n 0.1 0.2 0.3 0.4 0.5\n 0.6 0.7 0.8\n"), 1);
    let head = "Si\n5.43\n0.0 0.5 0.5\n0.5 0.0 0.5\n0.5 0.5 0.0\nSi\n2\n";
    let frame = |n: u32, z: &str| format!("Direct configuration= {n:5}\n 0.0 0.0 0.0\n 0.25 0.25 {z}\n");
    let steady = format!("{head}{}{}{}", frame(1, "0.25"), frame(2, "0.26"), frame(3, "0.27"));
    silicon("XDATCAR", &steady, 3);
    let changing = format!("{head}{}{head}{}", frame(1, "0.25"), frame(2, "0.26"));
    silicon("XDATCAR", &changing, 2);

    let cell = "      direct lattice vectors                 reciprocal lattice vectors\n     0.000000000  2.715000000  2.715000000    -0.184162063  0.184162063  0.184162063\n     2.715000000  0.000000000  2.715000000     0.184162063 -0.184162063  0.184162063\n     2.715000000  2.715000000  0.000000000     0.184162063  0.184162063 -0.184162063\n";
    let kinds = "   VRHFIN =Si: s2p2\n   ions per type =               2\n";
    let forces = |z: &str| {
        format!(
            " POSITION                                       TOTAL-FORCE (eV/Angst)\n -----\n      0.00000      0.00000      0.00000         0.000000      0.000000      0.000000\n      1.35750      1.35750      {z}         0.000000     -0.000000-1234.000000\n -----\n"
        )
    };
    silicon("OUTCAR", &format!("{kinds}{cell}{}{cell}{}", forces("1.35750"), forces("1.40000")), 2);

    let structure = |name: &str, z: &str| {
        format!(
            " <structure{name}>\n  <crystal>\n   <varray name=\"basis\" >\n    <v>       0.0       2.715       2.715 </v>\n    <v>       2.715       0.0       2.715 </v>\n    <v>       2.715       2.715       0.0 </v>\n   </varray>\n   <i name=\"volume\"> 40.0 </i>\n   <varray name=\"rec_basis\" >\n    <v> 1.0 2.0 3.0 </v>\n   </varray>\n  </crystal>\n  <varray name=\"positions\" >\n   <v>       0.0       0.0       0.0 </v>\n   <v>       0.25       0.25       {z} </v>\n  </varray>\n </structure>\n"
        )
    };
    let atoms = " <atominfo>\n  <atoms>       2 </atoms>\n  <array name=\"atoms\" >\n   <dimension dim=\"1\">ion</dimension>\n   <set>\n    <rc><c>Si</c><c>   1</c></rc>\n    <rc><c>Si</c><c>   1</c></rc>\n   </set>\n  </array>\n  <array name=\"atomtypes\" >\n   <set>\n    <rc><c>   2</c><c>Si</c><c> 28.085</c></rc>\n   </set>\n  </array>\n </atominfo>\n";
    let run = format!(
        "<?xml version=\"1.0\"?>\n<modeling>\n{atoms}{}{}{}{}</modeling>\n",
        structure(" name=\"initialpos\"", "0.25"),
        structure("", "0.25"),
        structure("", "0.26"),
        structure(" name=\"finalpos\"", "0.26")
    );
    silicon("vasprun.xml", &run, 2);
}

#[test]
fn other_crystals() {
    let aims = "lattice_vector 0.0 2.715 2.715\nlattice_vector 2.715 0.0 2.715\nlattice_vector 2.715 2.715 0.0\natom_frac 0.0 0.0 0.0 Si\n  initial_moment 1\natom 1.3575 1.3575 1.3575 Si\n";
    silicon("geometry.in", aims, 1);
    let cp2k = "&FORCE_EVAL\n &SUBSYS\n  &CELL\n   A 0.0 2.715 2.715\n   B 2.715 0.0 2.715\n   C 2.715 2.715 0.0\n  &END CELL\n  &COORD\n   SCALED\n   Si 0.0 0.0 0.0\n   Si 0.25 0.25 0.25\n  &END COORD\n &END SUBSYS\n&END FORCE_EVAL\n";
    silicon("si.inp", cp2k, 1);
    let siesta = "SystemName silicon\nNumberOfAtoms 2\n%block ChemicalSpeciesLabel\n 1 14 Si\n%endblock ChemicalSpeciesLabel\nLatticeConstant 5.43 Ang\n%block LatticeVectors\n 0.0 0.5 0.5\n 0.5 0.0 0.5\n 0.5 0.5 0.0\n%endblock LatticeVectors\nAtomicCoordinatesFormat ScaledCartesian\n%block AtomicCoordinatesAndAtomicSpecies\n 0.00 0.00 0.00 1\n 0.25 0.25 0.25 1\n%endblock AtomicCoordinatesAndAtomicSpecies\n";
    silicon("si.fdf", siesta, 1);
    let abinit = "acell 3*10.2612 # in bohr\nrprim 0.0 0.5 0.5\n 0.5 0.0 0.5\n 0.5 0.5 0.0\nntypat 1 znucl 14\nnatom 2 typat 2*1\nxred 0.0 0.0 0.0\n 1/4 1/4 1/4\n";
    silicon("si.abi", abinit, 1);
    let gro = "Water t= 0.0\n    3\n    1SOL     OW    1   0.100   0.200   0.300\n    1SOL    HW1    2   0.176   0.258   0.300\n    2NA      NA    3   1.000   1.000   1.000\n   1.80000   1.80000   1.80000\n";
    let steps = open("box.gro", &format!("{gro}{gro}")).unwrap();
    assert_eq!((steps.len(), symbols(&steps[0]).as_str()), (1, "O H Na"));
    near(&steps[0], 1, [1.76, 2.58, 3.]);
    assert_eq!(steps[0].cell_vectors[2][2], 18.);
}

#[test]
fn many_steps() {
    let frame = |z: u32| format!("2\nstep {z}\nC 0 0 {z}\nO 0 1.2 {z}\n");
    let text = format!("{}{}{}", frame(0), frame(1), frame(2));
    assert_eq!(open("run.xyz", &text).unwrap().len(), 3);
    // The program is still writing the last one.
    assert_eq!(open("run.xyz", &text[..text.len() - 8]).unwrap().len(), 2);
    let model = |n: u32| {
        format!(
            "MODEL {n}\nATOM      1  CA  ALA A   1       0.000   0.000  {n:6.3}  1.00  0.00           C\nENDMDL\n"
        )
    };
    assert_eq!(open("nmr.pdb", &format!("{}{}END\n", model(1), model(2))).unwrap().len(), 2);
    let step = |n: u32| format!("PRIMCOORD {n}\n1 1\nC 0.0 0.0 {n}.0\n");
    let text = format!("ANIMSTEPS 2\nCRYSTAL\nPRIMVEC\n4 0 0\n0 4 0\n0 0 4\n{}{}", step(1), step(2));
    let steps = open("run.axsf", &text).unwrap();
    assert_eq!((steps.len(), steps[1].atoms[0].z, steps[1].cell_vectors[1][1]), (2, 2., 4.));
    let dump = "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n2\nITEM: BOX BOUNDS pp pp pp\n0 5\n0 5\n0 5\nITEM: ATOMS id type x y z\n1 1 0 0 0\n2 2 1 1 1\n";
    assert_eq!(symbols(&open("a.dump", dump).unwrap()[0]), "Type 1 Type 2");
}

#[test]
fn files_of_atomforge() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut results: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let result = match read(&path) {
                Ok(steps) => {
                    let cell = if steps[0].has_unit_cell { " in a cell" } else { "" };
                    let count = steps[0].atoms.len();
                    // Everything that can be read can be drawn.
                    let scene = crate::model::scene(&steps[0], crate::model::Style::BallsAndSticks, 1);
                    assert!(scene.balls.len() >= count && scene.reach > 0., "{path:?}");
                    format!("{} × {count}{cell}", steps.len())
                }
                Err(_) => "refused".into(),
            };
            format!("{}: {result}", path.file_name().unwrap().to_string_lossy())
        })
        .collect();
    results.sort();
    if std::env::var_os("RECORD").is_some() {
        std::fs::write("tests/fixtures.txt", results.join("\n") + "\n").unwrap();
    }
    assert_eq!(results.join("\n"), include_str!("../tests/fixtures.txt").trim_end());
}

#[test]
fn files_that_are_something_else() {
    for (name, text) in [
        ("notes.log", "started\nfinished\n"),
        ("CMakeLists.in", "configure me"),
        ("POSCAR", ""),
        ("a.xyz", "not a number\n"),
        ("a.cif", "data_x\n_cell_length_a 5\n"),
        ("a.xyz", "99999999999\n\nH 0 0 0\n"),
        ("a.xyz", "1\n\nH 1e300 0 1e999\n"),
        ("é.pdb", "ATOM  é"),
        ("a.gro", "é\n1\nééééééééééééééééééééééé.é.é.é\n"),
        ("OUTCAR", "VRHFIN =Si: s2p2\n ions per type = 99999999\n"),
    ] {
        assert!(open(name, text).is_err(), "{name}: {text}");
    }
}
