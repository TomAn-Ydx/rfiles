// Property tests: a rule that must hold for every input, tried on a few hundred generated ones. The example tests next to the
// code pin the cases someone thought of; these look for the ones nobody did.

use proptest::prelude::*;
use rf_core::format::duration;
use rf_core::rename::validate;
use rf_core::sort::natural_cmp;
use rf_core::uri;
use std::cmp::Ordering;

// Names made of the characters that matter (slashes, spaces, dots, digits, letters, non-ASCII ones, a control character), so
// the generator hits them far more often than a plain `any::<String>()` would.
fn namey() -> impl Strategy<Value = String> {
    proptest::string::string_regex("[ab01 9./\\-_Zİıé%\\x01]{0,24}").unwrap()
}

proptest! {
    // Guards the file list's sort: natural_cmp must be a total order (a sort handed an inconsistent one may panic or leave
    // rows in an order that changes between frames). Reflexivity, antisymmetry, then transitivity.
    #[test]
    fn natural_cmp_is_a_total_order(a in namey(), b in namey(), c in namey()) {
        prop_assert_eq!(natural_cmp(&a, &a), Ordering::Equal);
        prop_assert_eq!(natural_cmp(&a, &b), natural_cmp(&b, &a).reverse());
        if natural_cmp(&a, &b) != Ordering::Greater && natural_cmp(&b, &c) != Ordering::Greater {
            prop_assert!(natural_cmp(&a, &c) != Ordering::Greater, "{a:?} {b:?} {c:?}");
        }
    }

    // Guards the player clock shown in the list: "h:mm:ss" / "m:ss" reads back as the seconds it was made from, for any
    // number of seconds (hours go past 24 and do not roll over).
    #[test]
    fn duration_reads_back_as_its_seconds(secs in any::<u64>()) {
        let s = duration(secs);
        let parts: Vec<u64> = s.split(':').map(|p| p.parse().unwrap()).collect();
        let back = parts.iter().fold(0u64, |acc, p| acc * 60 + p);
        prop_assert_eq!(back, secs, "{}", s);
    }

    // Guards the Trash and file:// links: any path's bytes, percent-encoded as a `.trashinfo` writes them, read back as the
    // same bytes (a name that is not UTF-8 included).
    #[test]
    fn a_percent_encoded_path_reads_back_as_its_bytes(bytes in proptest::collection::vec(any::<u8>(), 0..48)) {
        let text = uri::encode(&bytes, b"/-_.~!*'()");
        prop_assert!(text.is_ascii(), "{text:?}");
        prop_assert_eq!(uri::decode(&text), bytes);
    }

    // Guards the rename box: a name validate() accepts has no slash and no NUL, and is not empty, "." or "..", so the
    // rename can never reach outside the folder.
    #[test]
    fn a_name_validate_accepts_stays_in_its_folder(s in namey()) {
        if validate(&s).is_ok() {
            prop_assert!(!s.is_empty() && s != "." && s != "..", "{s:?}");
            prop_assert!(!s.contains('/') && !s.contains('\0'), "{s:?}");
        }
    }
}
