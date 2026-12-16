//! Preuve d'achat : le ticket de possession signé par Steam.
//!
//! Le joueur le prend sur son PC avec `outils/steam-ticket.ps1` : la `steam_api64.dll` de
//! sa copie du jeu, avec le client Steam ouvert sur le compte qui possède le jeu, rend un
//! ticket de session (`GetAuthSessionTicket`) qui contient le ticket de possession que
//! Steam a signé. Le fichier `steam-ticket.bin` est copié dans le dossier du jeu.
//!
//! Disposition (entiers petit-boutistes ; voir la fonction `parseAppTicket` de
//! node-steam-appticket, MIT, d'après laquelle ce code a été écrit) :
//!
//! ```text
//! ticket de session (facultatif)
//!   u32 20, u64 jeton, u64 identifiant du compte, u32 date du jeton
//!   u32 24, puis 24 octets d'en-tête de session
//!   u32 longueur de la suite (ticket de possession et signature)
//! ticket de possession (octets signés, longueur L comprise)
//!   u32 L, u32 version, u64 identifiant du compte, u32 AppID,
//!   u32 adresse externe, u32 adresse interne, u32 drapeaux,
//!   u32 date d'émission, u32 date de fin (secondes Unix),
//!   u16 n, n × u32 licences ; u16 m, m × (u32 AppID, u16 k, k × u32) contenus additionnels ;
//!   u16 réservé
//! signature : 128 octets, RSA PKCS #1 v1.5 sur le SHA-1 des L octets du ticket de possession
//! ```
//!
//! La signature est contrôlée avec la clé publique « System » de Steam (1024 bits), la même
//! que publient node-steam-crypto (MIT) et SteamKit. Au premier contrôle, le ticket doit
//! aussi ne pas être périmé (Steam le signe pour 21 jours) ; accepté, il est copié dans le
//! dossier privé de l'app, et les lancements suivants ne contrôlent plus que la signature,
//! l'AppID et la licence.
//!
//! Le ticket contient l'identifiant du compte Steam et une adresse IP : ce module ne les
//! garde pas, ne les écrit dans aucun journal et ne les rend pas.

use num_bigint::BigUint;
use sha1::{Digest, Sha1};
use std::path::{Path, PathBuf};

/// Nom du fichier du ticket, dans le dossier du jeu comme dans le dossier privé.
pub const NOM_TICKET: &str = "steam-ticket.bin";

/// Clé publique « System » de Steam : module (1024 bits) et exposant 17.
const STEAM_N: &str = "dfec1ad62c10662c17353a14b07c59117f9dd3d82b7ae3e015cd191e46e87b8774a2184631a9031479828ee945a24912a923687389cf69a1b16146bdc1bebfd6011bd881d4dc90fbfe4f527366cb9570d7c58eba1c7a3375a1623446bb60b78068fa13a77a8a374b9ec6f45d5f3a99f99ec43ae963a2bb881928e0e714c04289";
const STEAM_E: u32 = 17;

/// En-tête DigestInfo de SHA-1 (PKCS #1).
const SHA1_DIGEST_INFO: [u8; 15] = [0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04, 0x14];

/// Ce que le moteur retient d'un ticket accepté (ni compte ni adresse).
#[derive(Debug, Clone, PartialEq)]
pub struct Licence {
    pub app_id: u32,
    /// Date de fin du ticket (secondes Unix).
    pub fin: u64,
    pub licences: usize,
}

/// Raison d'un refus.
#[derive(Debug, Clone, PartialEq)]
pub enum Refus {
    Absent,
    Tronque,
    SansSignature,
    Signature,
    AutreJeu { attendu: u32, trouve: u32 },
    SansLicence,
    Perime,
}

impl Refus {
    /// Message pour le joueur (anglais, comme l'app).
    pub fn message(&self) -> String {
        let suite = "Make one on your Windows PC with outils/steam-ticket.ps1 (Steam open and signed in to the \
                     account that owns the game), copy it into the game folder and start again. \
                     See docs/getting-started.md, \"Proof of purchase\".";
        match self {
            Refus::Absent => format!(
                "No proof of purchase was found (steam-ticket.bin in the game folder).\n\nThis engine needs a proof of \
                 purchase signed by Steam. {suite}"
            ),
            Refus::Tronque | Refus::SansSignature => {
                format!("steam-ticket.bin is incomplete or is not a Steam ownership ticket.\n\n{suite}")
            }
            Refus::Signature => format!("steam-ticket.bin was changed or was not signed by Steam.\n\n{suite}"),
            Refus::AutreJeu { attendu, trouve } => format!(
                "steam-ticket.bin is for another Steam app ({trouve}), not for this game ({attendu}).\n\n{suite}"
            ),
            Refus::SansLicence => format!("steam-ticket.bin does not show a licence for the game.\n\n{suite}"),
            Refus::Perime => format!(
                "steam-ticket.bin has expired: it must be used within 21 days of being made. Once accepted, the app \
                 keeps it.\n\n{suite}"
            ),
        }
    }
}

struct Lecteur<'a> {
    d: &'a [u8],
    p: usize,
}

impl Lecteur<'_> {
    fn octets(&mut self, n: usize) -> Result<&[u8], Refus> {
        let f = self.p.checked_add(n).ok_or(Refus::Tronque)?;
        let s = self.d.get(self.p..f).ok_or(Refus::Tronque)?;
        self.p = f;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, Refus> {
        Ok(u16::from_le_bytes(self.octets(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, Refus> {
        Ok(u32::from_le_bytes(self.octets(4)?.try_into().unwrap()))
    }
}

/// Ticket découpé : octets signés, signature et champs utiles.
struct Decoupe<'a> {
    signe: &'a [u8],
    signature: &'a [u8],
    app_id: u32,
    fin: u32,
    licences: usize,
}

fn decouper(t: &[u8]) -> Result<Decoupe<'_>, Refus> {
    let mut l = Lecteur { d: t, p: 0 };
    if l.u32()? == 20 {
        l.octets(20)?;
        if l.u32()? != 24 {
            return Err(Refus::Tronque);
        }
        l.octets(24)?;
        let reste = l.u32()? as usize;
        if l.p.checked_add(reste) != Some(t.len()) {
            return Err(Refus::Tronque);
        }
    } else {
        l.p = 0;
    }
    let debut = l.p;
    let longueur = l.u32()? as usize;
    let fin_possession = debut.checked_add(longueur).ok_or(Refus::Tronque)?;
    if fin_possession > t.len() {
        return Err(Refus::Tronque);
    }
    let _version = l.u32()?;
    l.octets(8)?; // compte : ni lu ni gardé
    let app_id = l.u32()?;
    l.octets(12)?; // adresses et drapeaux : ni lus ni gardés
    let _emis = l.u32()?;
    let fin = l.u32()?;
    let licences = l.u16()? as usize;
    l.octets(licences * 4)?;
    for _ in 0..l.u16()? {
        l.u32()?;
        let k = l.u16()? as usize;
        l.octets(k * 4)?;
    }
    l.u16()?; // réservé
    if l.p > fin_possession {
        return Err(Refus::Tronque);
    }
    if fin_possession == t.len() {
        return Err(Refus::SansSignature);
    }
    if fin_possession + 128 != t.len() {
        return Err(Refus::Tronque);
    }
    Ok(Decoupe { signe: &t[debut..fin_possession], signature: &t[fin_possession..], app_id, fin, licences })
}

/// Signature RSA PKCS #1 v1.5 avec SHA-1, clé publique (n, e).
fn signature_valable(donnees: &[u8], signature: &[u8], n: &BigUint, e: &BigUint) -> bool {
    let k = n.bits().div_ceil(8) as usize;
    if signature.len() != k {
        return false;
    }
    let s = BigUint::from_bytes_be(signature);
    if &s >= n {
        return false;
    }
    let m = s.modpow(e, n).to_bytes_be();
    if m.len() > k {
        return false;
    }
    let mut em = vec![0u8; k - m.len()];
    em.extend_from_slice(&m);
    let mut attendu = vec![0x00, 0x01];
    attendu.resize(k - 3 - SHA1_DIGEST_INFO.len() - 20 + 2, 0xff);
    attendu.push(0x00);
    attendu.extend_from_slice(&SHA1_DIGEST_INFO);
    attendu.extend_from_slice(&Sha1::digest(donnees));
    em == attendu
}

fn cle_steam() -> (BigUint, BigUint) {
    (BigUint::parse_bytes(STEAM_N.as_bytes(), 16).expect("clé de Steam"), BigUint::from(STEAM_E))
}

/// Contrôle un ticket avec une clé donnée. `maintenant` : date du premier contrôle (le
/// ticket ne doit pas être périmé) ; `None` pour une copie déjà acceptée.
fn verifier_avec(t: &[u8], cle: &(BigUint, BigUint), app_id: u32, maintenant: Option<u64>) -> Result<Licence, Refus> {
    let d = decouper(t)?;
    if !signature_valable(d.signe, d.signature, &cle.0, &cle.1) {
        return Err(Refus::Signature);
    }
    if d.app_id != app_id {
        return Err(Refus::AutreJeu { attendu: app_id, trouve: d.app_id });
    }
    if d.licences == 0 {
        return Err(Refus::SansLicence);
    }
    if let Some(m) = maintenant
        && u64::from(d.fin) <= m
    {
        return Err(Refus::Perime);
    }
    Ok(Licence { app_id: d.app_id, fin: u64::from(d.fin), licences: d.licences })
}

/// Contrôle un ticket avec la clé de Steam.
pub fn verifier(t: &[u8], app_id: u32, maintenant: Option<u64>) -> Result<Licence, Refus> {
    verifier_avec(t, &cle_steam(), app_id, maintenant)
}

/// Où lire le ticket et où garder la copie acceptée.
#[derive(Debug, Clone, PartialEq)]
pub struct Achat {
    /// Ticket apporté par le joueur (par défaut `<dossier du jeu>/steam-ticket.bin`).
    pub ticket: PathBuf,
    /// Dossier privé de l'app (Android : stockage interne ; Mac : données de l'utilisateur).
    pub dossier_prive: PathBuf,
}

impl Achat {
    /// Réglages par défaut : `STELLA_TICKET` ou `<jeu>/steam-ticket.bin` ; `STELLA_DONNEES`
    /// ou le dossier de données de l'utilisateur.
    pub fn pour(jeu: &Path) -> Achat {
        let ticket = std::env::var_os("STELLA_TICKET").map(PathBuf::from).unwrap_or_else(|| jeu.join(NOM_TICKET));
        let dossier_prive =
            std::env::var_os("STELLA_DONNEES").map(PathBuf::from).unwrap_or_else(dossier_prive_par_defaut);
        Achat { ticket, dossier_prive }
    }
}

/// Mac : `~/Library/Application Support/Stella of The End` ; ailleurs :
/// `$XDG_DATA_HOME/stella-of-the-end` ou `~/.local/share/stella-of-the-end`.
pub fn dossier_prive_par_defaut() -> PathBuf {
    let maison = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "macos") {
        maison.join("Library/Application Support/Stella of The End")
    } else if let Some(x) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(x).join("stella-of-the-end")
    } else {
        maison.join(".local/share/stella-of-the-end")
    }
}

fn maintenant() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(u64::MAX)
}

/// Contrôle d'achat au démarrage : la copie gardée, sinon le ticket du joueur (non périmé),
/// qui est alors gardé.
pub fn controler(achat: &Achat, app_id: u32) -> Result<Licence, Refus> {
    controler_avec(achat, app_id, &cle_steam(), maintenant())
}

fn controler_avec(achat: &Achat, app_id: u32, cle: &(BigUint, BigUint), date: u64) -> Result<Licence, Refus> {
    let garde = achat.dossier_prive.join(NOM_TICKET);
    if let Ok(d) = std::fs::read(&garde)
        && let Ok(l) = verifier_avec(&d, cle, app_id, None)
    {
        return Ok(l);
    }
    let d = std::fs::read(&achat.ticket).map_err(|_| Refus::Absent)?;
    let l = verifier_avec(&d, cle, app_id, Some(date))?;
    if let Err(e) = garder(&garde, &d) {
        eprintln!("preuve d'achat acceptée mais non gardée ({e}) : elle sera redemandée après sa fin");
    }
    Ok(l)
}

/// Écrit la copie gardée (lisible par l'utilisateur seul), par un fichier temporaire.
fn garder(garde: &Path, d: &[u8]) -> std::io::Result<()> {
    let dossier = garde.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dossier)?;
    let tmp = dossier.join(format!("{NOM_TICKET}.tmp"));
    std::fs::write(&tmp, d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, garde)
}

#[cfg(test)]
mod essais {
    use super::*;

    // Clé RSA de 1024 bits fabriquée pour ces essais seulement (exposant 3).
    const ESSAI_N: &str = "beee9fcb9c08a20484dfda0442803c7b0ddcc09457b8cc2af622a02ff2a472dfb4cc49f6c71df93b29f2932d14245be21e75b19a0069337c53119d6e092149af606824afaa037f145c5d4d8e572f974437eedc546dc2eb7f6849bbdc8c64cea81d6c4b2749b4b8592dddee91e53a0aeea6e002dbab45722fc74ac3592d0bdd7f";
    const ESSAI_D: &str = "7f49bfdd12b06c03033fe6ad81aad2fcb3e88062e525dd71f96c6acaa1c2f73fcddd86a484bea627714c621e0d6d9296bef92111559b77a83761139eb0c0dbc917c6d81c21400d2dbc3862c7a58725bb86031b2049b42e33e329127a2e4946dc433ee9a8d59912f2a98c67fcf71d763ac45620f1b77a26181dcd4f792220f38b";
    const JEU: u32 = 2510770;
    const DATE: u64 = 1_800_000_000;

    fn cle() -> (BigUint, BigUint) {
        (BigUint::parse_bytes(ESSAI_N.as_bytes(), 16).unwrap(), BigUint::from(3u32))
    }

    fn signer(donnees: &[u8]) -> Vec<u8> {
        let (n, _) = cle();
        let d = BigUint::parse_bytes(ESSAI_D.as_bytes(), 16).unwrap();
        let mut em = vec![0x00, 0x01];
        em.resize(128 - 3 - 15 - 20 + 2, 0xff);
        em.push(0);
        em.extend_from_slice(&SHA1_DIGEST_INFO);
        em.extend_from_slice(&Sha1::digest(donnees));
        let s = BigUint::from_bytes_be(&em).modpow(&d, &n).to_bytes_be();
        let mut v = vec![0u8; 128 - s.len()];
        v.extend_from_slice(&s);
        v
    }

    /// Ticket de possession fabriqué (compte et adresses factices), signé ou non.
    fn possession(app_id: u32, fin: u32, licences: &[u32], signe: bool) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&4u32.to_le_bytes()); // version
        c.extend_from_slice(&1u64.to_le_bytes()); // compte factice
        c.extend_from_slice(&app_id.to_le_bytes());
        c.extend_from_slice(&[0; 12]);
        c.extend_from_slice(&((fin - 21 * 86400).to_le_bytes()));
        c.extend_from_slice(&fin.to_le_bytes());
        c.extend_from_slice(&(licences.len() as u16).to_le_bytes());
        for l in licences {
            c.extend_from_slice(&l.to_le_bytes());
        }
        c.extend_from_slice(&0u16.to_le_bytes()); // contenus additionnels
        c.extend_from_slice(&0u16.to_le_bytes()); // réservé
        let mut t = ((c.len() + 4) as u32).to_le_bytes().to_vec();
        t.extend_from_slice(&c);
        if signe {
            let s = signer(&t);
            t.extend_from_slice(&s);
        }
        t
    }

    /// Le même dans un ticket de session, comme le rend `GetAuthSessionTicket`.
    fn session(p: &[u8]) -> Vec<u8> {
        let mut t = 20u32.to_le_bytes().to_vec();
        t.extend_from_slice(&[0; 20]);
        t.extend_from_slice(&24u32.to_le_bytes());
        t.extend_from_slice(&[0; 24]);
        t.extend_from_slice(&(p.len() as u32).to_le_bytes());
        t.extend_from_slice(p);
        t
    }

    fn valable() -> Vec<u8> {
        session(&possession(JEU, (DATE + 86400) as u32, &[123456], true))
    }

    #[test]
    fn ticket_valable() {
        let l = verifier_avec(&valable(), &cle(), JEU, Some(DATE)).unwrap();
        assert_eq!(l, Licence { app_id: JEU, fin: DATE + 86400, licences: 1 });
        // Ticket de possession seul, sans en-tête de session.
        let p = possession(JEU, (DATE + 86400) as u32, &[1, 2], true);
        assert_eq!(verifier_avec(&p, &cle(), JEU, Some(DATE)).unwrap().licences, 2);
    }

    #[test]
    fn ticket_perime() {
        assert_eq!(verifier_avec(&valable(), &cle(), JEU, Some(DATE + 86400)), Err(Refus::Perime));
        // Une copie déjà acceptée ne se périme pas.
        assert!(verifier_avec(&valable(), &cle(), JEU, None).is_ok());
    }

    #[test]
    fn autre_jeu_et_sans_licence() {
        let t = session(&possession(480, (DATE + 86400) as u32, &[1], true));
        assert_eq!(verifier_avec(&t, &cle(), JEU, Some(DATE)), Err(Refus::AutreJeu { attendu: JEU, trouve: 480 }));
        let t = session(&possession(JEU, (DATE + 86400) as u32, &[], true));
        assert_eq!(verifier_avec(&t, &cle(), JEU, Some(DATE)), Err(Refus::SansLicence));
    }

    #[test]
    fn ticket_modifie() {
        let t = valable();
        // Chaque octet du ticket de possession et de la signature est couvert.
        for i in 56..t.len() {
            let mut x = t.clone();
            x[i] ^= 0x01;
            assert!(verifier_avec(&x, &cle(), JEU, Some(DATE)).is_err(), "octet {i} modifié accepté");
        }
        // Signé par une autre clé : la clé de Steam le refuse.
        assert_eq!(verifier(&t, JEU, Some(DATE)), Err(Refus::Signature));
    }

    #[test]
    fn signature_absente_et_tronque() {
        let t = session(&possession(JEU, (DATE + 86400) as u32, &[1], false));
        assert_eq!(verifier_avec(&t, &cle(), JEU, Some(DATE)), Err(Refus::SansSignature));
        let t = valable();
        for n in [0, 3, 20, 51, 60, 100, t.len() - 1] {
            assert!(verifier_avec(&t[..n], &cle(), JEU, Some(DATE)).is_err(), "tronqué à {n} accepté");
        }
        assert_eq!(verifier_avec(&[], &cle(), JEU, Some(DATE)), Err(Refus::Tronque));
    }

    #[test]
    fn copie_gardee_puis_seule_suffit() {
        let d = std::env::temp_dir().join(format!("stella-ticket-essai-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let a = Achat { ticket: d.join("jeu").join(NOM_TICKET), dossier_prive: d.join("prive") };
        assert_eq!(controler_avec(&a, JEU, &cle(), DATE), Err(Refus::Absent));
        std::fs::create_dir_all(d.join("jeu")).unwrap();
        std::fs::write(&a.ticket, valable()).unwrap();
        // Trop tard pour un premier contrôle.
        assert_eq!(controler_avec(&a, JEU, &cle(), DATE + 86400), Err(Refus::Perime));
        assert!(!a.dossier_prive.join(NOM_TICKET).exists());
        // À temps : accepté et gardé ; ensuite le ticket du jeu peut disparaître.
        assert!(controler_avec(&a, JEU, &cle(), DATE).is_ok());
        std::fs::remove_file(&a.ticket).unwrap();
        assert!(controler_avec(&a, JEU, &cle(), DATE + 365 * 86400).is_ok());
        // Une copie gardée modifiée ne vaut plus rien.
        let g = a.dossier_prive.join(NOM_TICKET);
        let mut x = std::fs::read(&g).unwrap();
        let n = x.len();
        x[n - 1] ^= 1;
        std::fs::write(&g, x).unwrap();
        assert_eq!(controler_avec(&a, JEU, &cle(), DATE), Err(Refus::Absent));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Essai facultatif sur un vrai ticket : `STELLA_TICKET=<fichier>`. Contrôle la
    /// signature de Steam, l'AppID du jeu et la licence ; n'affiche rien du ticket.
    #[test]
    fn vrai_ticket() {
        let Some(f) = std::env::var_os("STELLA_TICKET") else {
            eprintln!("STELLA_TICKET absent : essai sauté");
            return;
        };
        let t = std::fs::read(f).expect("STELLA_TICKET illisible");
        let l = verifier(&t, JEU, None).expect("vrai ticket refusé");
        assert!(l.licences >= 1);
        let mut x = t.clone();
        let i = x.len() - 140; // dans les octets signés
        x[i] ^= 1;
        assert!(verifier(&x, JEU, None).is_err(), "vrai ticket modifié accepté");
        eprintln!("vrai ticket : accepté ; {}", if l.fin > maintenant() { "dans ses 21 jours" } else { "périmé pour un premier contrôle" });
    }
}
