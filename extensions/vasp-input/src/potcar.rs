//! What a POTCAR says about each kind of atom.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Potential {
    pub symbol: String,
    /// The energy cutoff that it needs, in eV.
    pub cutoff: f64,
    pub electrons: f64,
}

pub fn potentials(potcar: &str) -> Vec<Potential> {
    let mut all: Vec<Potential> = vec![];
    for line in potcar.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("VRHFIN") {
            let symbol = rest.trim_start_matches([' ', '=']).split(':').next().unwrap_or_default().trim();
            all.push(Potential { symbol: symbol.to_owned(), ..Default::default() });
        }
        let value = |name: &str| -> Option<f64> {
            let rest = line.split(name).nth(1)?.trim_start_matches([' ', '=']);
            rest.split([' ', ';']).next()?.parse().ok()
        };
        let Some(last) = all.last_mut() else { continue };
        if line.starts_with("ENMAX") {
            last.cutoff = value("ENMAX").unwrap_or(0.);
        } else if line.starts_with("POMASS") {
            last.electrons = value("ZVAL").unwrap_or(0.);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_potcar_says_what_each_element_needs() {
        let potcar = "  PAW_PBE Fe 06Sep2000\n   VRHFIN =Fe:  d7 s1\n   ENMAX  =  267.882; ENMIN  =  200.911 eV\n   POMASS =   55.847; ZVAL   =    8.000    mass and valenz\n  PAW_PBE O\n   VRHFIN =O: s2p4\n   ENMAX  =  400.000; ENMIN  =  300.000 eV\n   POMASS =   16.000; ZVAL   =    6.000    mass and valenz\n";
        let all = potentials(potcar);
        assert_eq!(all[0], Potential { symbol: "Fe".into(), cutoff: 267.882, electrons: 8. });
        assert_eq!((all.len(), all[1].cutoff), (2, 400.));
    }
}
