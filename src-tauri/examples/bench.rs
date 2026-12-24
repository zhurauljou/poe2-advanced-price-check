use flate2::read::GzDecoder;
use poe2_price_checker_lib::api::NinjaRates;
use poe2_price_checker_lib::parser::parse_item;
use poe2_price_checker_lib::pricing::{prepare, TradeDicts};
use poe2_price_checker_lib::stats::StatsIndex;
use poe2_price_checker_lib::weights::weight;
use rustc_hash::FxHashMap;
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, Visitor};
use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use std::time::Instant;

const FIXTURES_DIR: &str = r"..\test\fixtures";
const STATS_SAMPLE_PATH: &str = r"..\test\fixtures\stats-sample.json";
const STATS_FULL_GZ_PATH: &str = r"..\test\fixtures\data\stats.json.gz";
const WEIGHTS_PATH: &str = r"..\data\weights.json";

fn load_fixtures() -> Vec<(String, String)> {
    let mut entries: Vec<(String, String)> = Vec::new();
    for entry in fs::read_dir(Path::new(FIXTURES_DIR)).expect("read fixtures dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("txt") {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let text = fs::read_to_string(&path).expect("read fixture");
            entries.push((name, text));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn load_full_stats_bytes() -> Vec<u8> {
    if let Ok(appdata) = env::var("APPDATA") {
        let p = Path::new(&appdata)
            .join("PoE 2 Price Checker")
            .join("cache")
            .join("stats.json");
        if let Ok(b) = fs::read(&p) {
            return b;
        }
    }
    let f = File::open(STATS_FULL_GZ_PATH).expect("open stats.json.gz");
    let mut gz = GzDecoder::new(f);
    let mut buf = Vec::new();
    gz.read_to_end(&mut buf).expect("decompress stats.json.gz");
    buf
}

fn load_cache_pair() -> (Vec<u8>, Vec<u8>) {
    if let Ok(appdata) = env::var("APPDATA") {
        let base = Path::new(&appdata)
            .join("PoE 2 Price Checker")
            .join("cache");
        if let (Ok(items), Ok(stat)) = (
            fs::read(base.join("items.json")),
            fs::read(base.join("static.json")),
        ) {
            return (items, stat);
        }
    }
    (b"{\"result\":[]}".to_vec(), b"{\"result\":[]}".to_vec())
}

fn median(vals: &mut [f64]) -> f64 {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        (vals[mid - 1] + vals[mid]) / 2.0
    }
}

/// Streaming zero-DOM parser for `weights.json` class item counts.
fn parse_class_counts_bytes(bytes: &[u8]) -> FxHashMap<String, i64> {
    let mut out = FxHashMap::default();
    struct RootSeed<'a>(&'a mut FxHashMap<String, i64>);
    impl<'de, 'a> DeserializeSeed<'de> for RootSeed<'a> {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de, 'a> Visitor<'de> for RootSeed<'a> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("weights root object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                if key == "classes" {
                    map.next_value_seed(ClassesSeed(self.0))?;
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(())
        }
    }
    struct ClassesSeed<'a>(&'a mut FxHashMap<String, i64>);
    impl<'de, 'a> DeserializeSeed<'de> for ClassesSeed<'a> {
        type Value = ();
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de, 'a> Visitor<'de> for ClassesSeed<'a> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("classes map")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
            while let Some(cls) = map.next_key::<String>()? {
                let items = map.next_value_seed(ClassItemsSeed)?;
                self.0.insert(cls, items);
            }
            Ok(())
        }
    }
    struct ClassItemsSeed;
    impl<'de> DeserializeSeed<'de> for ClassItemsSeed {
        type Value = i64;
        fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<i64, D::Error> {
            d.deserialize_map(self)
        }
    }
    impl<'de> Visitor<'de> for ClassItemsSeed {
        type Value = i64;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("class entry object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<i64, A::Error> {
            let mut items = 0i64;
            while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                if key == "items" {
                    items = map.next_value::<i64>()?;
                } else {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            Ok(items)
        }
    }
    let mut de = serde_json::Deserializer::from_slice(bytes);
    let _ = RootSeed(&mut out).deserialize(&mut de);
    out
}

fn dump_fixture_verify(
    label: &str,
    name: &str,
    text: &str,
    idx: &StatsIndex,
    classes: &FxHashMap<String, i64>,
) {
    let Some(item) = parse_item(text) else {
        println!("{label}|{name}|NULL");
        return;
    };
    let mut props: Vec<(&str, f64)> = item.props.iter().map(|(k, v)| (k.as_str(), *v)).collect();
    props.sort_by(|a, b| a.0.cmp(b.0));
    let props_str = props
        .iter()
        .map(|(k, v)| format!("{k}={v:.4}"))
        .collect::<Vec<_>>()
        .join(",");
    let has_cls = if classes.contains_key(&item.item_class) {
        1
    } else {
        0
    };
    println!(
        "{label}|{name}|cls={}|rar={}|name={}|base={}|ilvl={:?}|qual={:?}|qk={:?}|sock={}|req={:?}|cor={}|uni={}|adv={}|props=[{props_str}]|plen={}|alen={}|hc={has_cls}",
        item.item_class,
        item.rarity,
        item.name,
        item.base_type,
        item.ilvl,
        item.quality,
        item.quality_kind,
        item.sockets,
        item.req_level,
        item.corrupted,
        item.unidentified,
        item.advanced,
        item.properties.len(),
        item.affixes.len(),
    );
    for (i, ml) in item.mod_lines.iter().enumerate() {
        let rng = ml
            .range
            .as_ref()
            .map(|r| format!("{:.4}..{:.4}", r.lo, r.hi))
            .unwrap_or_default();
        println!(
            "  ML[{i}] tag={} tier={:?} rng=[{rng}] tr={:?} text={:?}",
            ml.tag, ml.tier, ml.text_range, ml.text
        );
    }
    let matched = idx.match_mods(&item);
    for (i, m) in matched.iter().enumerate() {
        let w = weight(&item.item_class, m.template.as_deref(), m.tier, None, None);
        println!(
            "  MM[{i}] id={:?} tag={} tier={:?} val={:?} flip={} frg={} parts={} imp={:.2} key={}",
            m.stat_id,
            m.tag,
            m.tier,
            m.value,
            m.flipped,
            m.forged,
            m.parts.as_ref().map(|p| p.len()).unwrap_or(0),
            w.importance,
            w.key
        );
    }
}

fn run_verify(
    fixtures: &[(String, String)],
    sample_bytes: &[u8],
    full_bytes: &[u8],
    weights_bytes: &[u8],
) {
    let mut sample_idx = StatsIndex::default();
    assert!(sample_idx.build_sample_from_bytes(sample_bytes));

    let mut full_idx = StatsIndex::default();
    assert!(full_idx.build_from_bytes(full_bytes));

    let classes = parse_class_counts_bytes(weights_bytes);

    for (name, text) in fixtures {
        dump_fixture_verify("S", name, text, &sample_idx, &classes);
    }
    for (name, text) in fixtures {
        dump_fixture_verify("F", name, text, &full_idx, &classes);
    }
    println!("DONE|fixtures={}", fixtures.len());
}

fn run_bench(
    iters: usize,
    fixtures: &[(String, String)],
    sample_bytes: &[u8],
    full_bytes: &[u8],
    items_bytes: &[u8],
    static_bytes: &[u8],
    weights_bytes: &[u8],
) {
    // Suite A: Blood-compatible (stats-sample.json + weights.json)
    let mut sample_load_times: Vec<f64> = Vec::with_capacity(20);
    let mut sample_idx = StatsIndex::default();
    let mut class_counts: FxHashMap<String, i64> = FxHashMap::default();
    for _ in 0..20 {
        let t0 = Instant::now();
        assert!(sample_idx.build_sample_from_bytes(sample_bytes));
        class_counts = parse_class_counts_bytes(weights_bytes);
        sample_load_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    for _ in 0..20 {
        for (_, text) in fixtures {
            let Some(item) = parse_item(text) else {
                continue;
            };
            let matched = sample_idx.match_mods(&item);
            for m in &matched {
                if m.stat_id.is_some() {
                    let _ = weight(&item.item_class, m.template.as_deref(), m.tier, None, None);
                }
            }
        }
    }
    let mut checksum_sample: i64 = 0;
    let t0 = Instant::now();
    for _ in 0..iters {
        for (_, text) in fixtures {
            let Some(item) = parse_item(text) else {
                continue;
            };
            checksum_sample += item.mod_lines.len() as i64
                + item.ilvl.unwrap_or(0) as i64
                + *item.props.get("es").unwrap_or(&0.0) as i64
                + *item.props.get("ar").unwrap_or(&0.0) as i64;
            let matched = sample_idx.match_mods(&item);
            checksum_sample += *class_counts.get(&item.item_class).unwrap_or(&0);
            for m in &matched {
                if m.stat_id.is_some() {
                    let w = weight(&item.item_class, m.template.as_deref(), m.tier, None, None);
                    checksum_sample += (w.importance * 100.0).round() as i64;
                }
            }
        }
    }
    let hot_sample_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let total_items = iters * fixtures.len();
    let us_per_item_sample = (hot_sample_ms * 1000.0) / total_items as f64;
    let dict_sample_load_median_ms = median(&mut sample_load_times);

    // Suite B: Production full dicts (stats.json + items.json + static.json + prepare)
    let mut full_load_times: Vec<f64> = Vec::with_capacity(10);
    let mut full_idx = StatsIndex::default();
    let mut dicts = TradeDicts::default();
    for _ in 0..10 {
        let t0 = Instant::now();
        assert!(full_idx.build_from_bytes(full_bytes));
        dicts.build_from_bytes(items_bytes, static_bytes);
        full_load_times.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let empty_ninja = HashMap::new();
    let empty_rates = NinjaRates::default();
    for _ in 0..20 {
        for (_, text) in fixtures {
            let Some(item) = parse_item(text) else {
                continue;
            };
            let _ = prepare(item, &full_idx, &dicts, &empty_ninja, &empty_rates);
        }
    }
    let mut checksum_full: i64 = 0;
    let t1 = Instant::now();
    for _ in 0..iters {
        for (_, text) in fixtures {
            let Some(item) = parse_item(text) else {
                continue;
            };
            let prep = prepare(item, &full_idx, &dicts, &empty_ninja, &empty_rates);
            checksum_full += prep.item.mods.len() as i64
                + prep.filters.mods.len() as i64
                + prep.filters.props.len() as i64;
            for fm in &prep.filters.mods {
                if fm.stat_id.is_some() {
                    checksum_full += (fm.importance * 100.0).round() as i64;
                }
            }
        }
    }
    let hot_full_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let us_per_item_full = (hot_full_ms * 1000.0) / total_items as f64;
    let dict_full_load_median_ms = median(&mut full_load_times);

    println!(
        "{{\"fixtures\":{},\"iters\":{},\"total_items\":{},\"dict_sample_load_median_ms\":{:.3},\"hot_sample_ms\":{:.3},\"us_per_item_sample\":{:.3},\"checksum_sample\":{},\"dict_full_load_median_ms\":{:.3},\"hot_full_ms\":{:.3},\"us_per_item_full\":{:.3},\"checksum_full\":{}}}",
        fixtures.len(),
        iters,
        total_items,
        dict_sample_load_median_ms,
        hot_sample_ms,
        us_per_item_sample,
        checksum_sample,
        dict_full_load_median_ms,
        hot_full_ms,
        us_per_item_full,
        checksum_full
    );
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let fixtures = load_fixtures();
    let sample_bytes = fs::read(STATS_SAMPLE_PATH).expect("read stats-sample.json");
    let full_bytes = load_full_stats_bytes();
    let (items_bytes, static_bytes) = load_cache_pair();
    let weights_bytes = fs::read(WEIGHTS_PATH).expect("read weights.json");

    match args.get(1).map(|s| s.as_str()) {
        Some("--verify") => run_verify(&fixtures, &sample_bytes, &full_bytes, &weights_bytes),
        Some("--bench") => {
            let iters = args
                .get(2)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1000);
            run_bench(
                iters,
                &fixtures,
                &sample_bytes,
                &full_bytes,
                &items_bytes,
                &static_bytes,
                &weights_bytes,
            );
        }
        _ => {
            eprintln!("Usage: bench --verify | --bench <iters>");
            std::process::exit(2);
        }
    }
}
