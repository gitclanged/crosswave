//! Ties a pack to the folder of one wallpaper.
//!
//! Wallpaper Engine shows a page only files from its own folder, so the pack has to lie there. It is encrypted, and the key
//! follows from where the folder is. Anywhere else, as in a folder that came from the Steam Workshop, the page gets
//! nothing. This keeps a copy from working and the data out of plain sight. It is no secret from anyone who reads this
//! file, because whoever has the folder can work out the key for its old place.
//!
//! Layout: the magic, the salt, the number of places, the pack's key once for each of them, a checksum and the pack.

use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

const MAGIC: &[u8; 8] = b"CWLOCK\x01\n";
/// Length of an HMAC-SHA1, which is all the cryptography here.
const BLOCK: usize = 20;

/// Random numbers for one [`lock`].
#[derive(Clone, Copy, Debug)]
pub struct Dice {
    pub salt: [u8; 16],
    pub key: [u8; BLOCK],
}

fn mac(key: &[u8], parts: &[&[u8]]) -> [u8; BLOCK] {
    let keyed = Hmac::<Sha1>::new_from_slice(key).expect("HMAC takes keys of any length");
    parts.iter().fold(keyed, |mac, part| mac.chain_update(part)).finalize().into_bytes().into()
}

fn mix(data: &mut [u8], with: &[u8]) {
    data.iter_mut().zip(with).for_each(|(byte, with)| *byte ^= with);
}

/// Encrypts or decrypts: the key's HMAC of a counter is as good as random numbers.
fn scramble(data: &mut [u8], key: &[u8]) {
    for (block, counter) in data.chunks_mut(BLOCK).zip(0_u32..) {
        mix(block, &mac(key, &[b"pack", &counter.to_le_bytes()]));
    }
}

/// Encrypts a pack for a folder. It may have several names, so `places` can hold more than one result of [`folder`].
pub fn lock(pack: &[u8], places: &[String], dice: &Dice) -> Vec<u8> {
    let mut data = pack.to_vec();
    scramble(&mut data, &dice.key);
    let mut out = MAGIC.to_vec();
    out.extend(dice.salt);
    out.push(u8::try_from(places.len()).expect("a folder has one or two names"));
    for place in places {
        let mut key = dice.key;
        mix(&mut key, &mac(&dice.salt, &[place.as_bytes()]));
        out.extend(key);
    }
    out.extend(mac(&dice.key, &[b"check", &data]));
    out.extend(data);
    out
}

/// Gives back the pack if it was locked for this place.
pub fn unlock(locked: &[u8], place: &str) -> Option<Vec<u8>> {
    let (salt, rest) = locked.strip_prefix(MAGIC)?.split_first_chunk::<16>()?;
    let (&places, rest) = rest.split_first()?;
    let (keys, rest) = rest.split_at_checked(usize::from(places) * BLOCK)?;
    let (check, data) = rest.split_at_checked(BLOCK)?;
    let own = mac(salt, &[place.as_bytes()]);
    let key = keys.as_chunks::<BLOCK>().0.iter().find_map(|key| {
        let mut key = *key;
        mix(&mut key, &own);
        (mac(&key, &[b"check", data]) == check).then_some(key)
    })?;
    let mut data = data.to_vec();
    scramble(&mut data, &key);
    Some(data)
}

/// One spelling for each folder, whoever names it: Windows, Steam or a browser.
pub fn folder(path: &str) -> String {
    // Wallpaper Engine leaves a literal percent sign in the address. Both sides must decode exactly once.
    let path = decode(path).replace('\\', "/");
    let path = match path.strip_prefix("//?/") {
        Some(long) => long.strip_prefix("UNC").map_or_else(|| long.to_owned(), |share| format!("/{share}")),
        None => path,
    };
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let start = if path.starts_with("//") { "//" } else { "" };
    // Windows does not tell upper and lower case apart.
    (start.to_owned() + &parts.join("/")).chars().flat_map(char::to_lowercase).collect()
}

/// The place of the folder that holds a page with this address.
pub fn folder_of_page(address: &str) -> String {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let path = match address.split_at_checked(5) {
        Some((scheme, path)) if scheme.eq_ignore_ascii_case("file:") => path,
        _ => address,
    };
    // Three slashes are this PC, and two are the name of another.
    let path = path.strip_prefix("///").unwrap_or(path);
    folder(path.rsplit_once('/').map_or("", |(folder, _)| folder))
}

fn decode(text: &str) -> String {
    let (mut out, mut rest) = (Vec::new(), text.as_bytes());
    while let Some((&byte, tail)) = rest.split_first() {
        let digit = |i: usize| tail.get(i).and_then(|digit| char::from(*digit).to_digit(16));
        if let (b'%', Some(high), Some(low)) = (byte, digit(0), digit(1)) {
            out.push((high * 16 + low) as u8);
            rest = &tail[2..];
        } else {
            out.push(byte);
            rest = tail;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a folder came from the Steam Workshop.
pub fn from_workshop(place: &str) -> bool {
    format!("{place}/").contains("/steamapps/workshop/content/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DICE: Dice = Dice { salt: [7; 16], key: [9; BLOCK] };
    const HOME: &str =
        r"C:\Program Files (x86)\Steam\steamapps\common\wallpaper_engine\projects\myprojects\crosswave-export";

    fn pack() -> Vec<u8> {
        (0..5000_u32).map(|i| ((i * i) >> 3) as u8).collect()
    }

    #[test]
    fn a_pack_opens_only_where_it_was_locked() {
        let pack = pack();
        let locked = lock(&pack, &[folder(HOME), folder(r"\\?\D:\Games\crosswave-export")], &DICE);
        assert_eq!(unlock(&locked, &folder(HOME)).as_ref(), Some(&pack));
        assert_eq!(unlock(&locked, "d:/games/crosswave-export").as_ref(), Some(&pack));
        for other in [
            "",
            "c:/program files (x86)/steam/steamapps/workshop/content/431960/1234567890",
            &(folder(HOME) + "-2"),
            &folder(&HOME.replace("C:", "D:")),
        ] {
            assert_eq!(unlock(&locked, other), None, "{other}");
        }
        assert_eq!(unlock(&lock(&pack, &[], &DICE), ""), None);
        assert_eq!(unlock(&lock(&[], &["x".to_owned()], &DICE), "x"), Some(Vec::new()));
    }

    #[test]
    fn nothing_of_the_pack_can_be_seen() {
        let pack = vec![b'a'; 4000];
        let locked = lock(&pack, &[folder(HOME)], &DICE);
        assert!(!locked.windows(4).any(|w| w == b"aaaa"));
        // Nor do two blocks look alike, as they would without a counter.
        let blocks: std::collections::BTreeSet<&[u8; BLOCK]> = locked.as_chunks().0.iter().collect();
        assert_eq!(blocks.len(), locked.len() / BLOCK);
        // Another export of the same pack looks different.
        let other = lock(&pack, &[folder(HOME)], &Dice { salt: [8; 16], key: [1; BLOCK] });
        assert!(locked.iter().zip(&other).skip(MAGIC.len()).filter(|(a, b)| a == b).count() < 100);
    }

    #[test]
    fn damage_is_always_noticed() {
        let pack = &pack()[..300];
        let good = lock(pack, &["a".to_owned(), "b".to_owned()], &DICE);
        for length in 0..good.len() {
            assert_eq!(unlock(&good[..length], "a"), None, "{length}");
        }
        for at in 0..good.len() {
            let mut bad = good.clone();
            bad[at] ^= 0x10;
            // Only the key for the other place may change without a difference here.
            let other = (MAGIC.len() + 17 + BLOCK..MAGIC.len() + 17 + 2 * BLOCK).contains(&at);
            assert_eq!(unlock(&bad, "a").is_some(), other, "{at}");
        }
    }

    #[test]
    fn a_page_and_windows_name_the_same_folder() {
        for (path, page) in [
            (
                HOME,
                "file:///C:/Program%20Files%20(x86)/Steam/steamapps/common/wallpaper_engine/projects/myprojects/crosswave-export/index.html",
            ),
            // The registry has Steam's folder like this.
            (r"c:/program files (x86)/steam\x", "file:///C:/Program%20Files%20(x86)/Steam/x/index.html?a=b/c#d/e"),
            (r"d:\SteamLibrary\x\", "FILE:///D:/SteamLibrary/x/index.html"),
            (
                r"\\?\D:\Spiele\Übergröße\Ёлка\x",
                "file:///d:/spiele/%C3%9Cbergr%C3%B6%C3%9Fe/%D0%81%D0%BB%D0%BA%D0%B0/x/",
            ),
            (r"D:\Spiele\übergröße\ёЛКА\x", "file:///D:/Spiele/Übergröße/Ёлка/x/index.html"),
            (r"E:\100% #1 [new]\it's\x", "file:///E:/100%25%20%231%20[new]/it's/x/index.html"),
            (r"E:\50%zz\x", "file:///E:/50%zz/x/index.html"),
            (r"\\Server\Games\Steam\x", "file://server/Games/Steam/x/index.html"),
            (r"\\?\UNC\server\games\steam\x", "file://server/Games/Steam/x/index.html"),
            (r"Z:\Steam\x", "file:///Z:/Steam//x/index.html"),
            // Addresses that Wallpaper Engine itself has given. It leaves a percent sign as it is.
            (r"C:\Games\Steam Library\we-odd\c #1", "file:///C:/Games/Steam%20Library/we-odd/c%20%231/index.html"),
            (r"C:\Games\Steam Library\we-odd\d 100%", "file:///C:/Games/Steam%20Library/we-odd/d%20100%/index.html"),
            (r"C:\Games\Steam Library\we-odd\f (x86)", "file:///C:/Games/Steam%20Library/we-odd/f%20(x86)/index.html"),
        ] {
            assert_eq!(folder(path), folder_of_page(page), "{path}");
        }
        assert_eq!(folder(r"\\?\UNC\Server\Games"), "//server/games");
        assert_eq!(folder_of_page("file:///C:/Übung/index.html"), "c:/übung");
        // The name of a PC is not a folder.
        assert_ne!(folder_of_page("file://c/x/index.html"), folder(r"C:\x"));
        for odd in ["", "file:", "file://", "é", "%", "%f", "index.html", "a%ff/b"] {
            folder_of_page(odd);
        }
    }

    #[test]
    fn wallpaper_engine_keeps_literal_percent_signs() {
        for (name, address) in [
            ("Games%20One", "Games%20One"),
            ("Test%41", "Test%41"),
            ("100%AB", "100%AB"),
            ("100%", "100%"),
            ("C #1", "C%20%231"),
            ("50% off", "50%%20off"),
            ("Büro", "B%C3%BCro"),
            ("ü%20%41 #1%AB%", "%C3%BC%20%41%20%231%AB%"),
            ("a%2520b", "a%2520b"),
        ] {
            assert_eq!(
                folder(&format!(r"D:\{name}\x")),
                folder_of_page(&format!("file:///D:/{address}/x/index.html")),
                "{name}"
            );
        }
        assert_eq!(folder("Games%20One"), folder("Games One"));
        assert_eq!(folder("Test%41"), "testa");
        assert_eq!(folder("a%2520b"), "a%20b");
    }

    #[test]
    fn folders_of_the_workshop_are_known() {
        for (address, want) in [
            ("file:///D:/Steam/SteamApps/Workshop/content/431960/123/index.html", true),
            ("file:///D:/Steam/steamapps%2Fworkshop/content/431960/123/index.html", true),
            ("file:///D:/Steam/steamapps/common/wallpaper_engine/projects/myprojects/x/index.html", false),
            ("file:///D:/my%20steamapps/workshop/contents/x/index.html", false),
        ] {
            assert_eq!(from_workshop(&folder_of_page(address)), want, "{address}");
        }
    }
}
