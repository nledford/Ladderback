//! Merged migrations are append-only. Every installed database records each
//! applied migration's checksum in `_sqlx_migrations`, and the store refuses to
//! open one whose recorded checksum no longer matches the embedded file. The
//! maintainer's machines run builds from `main`, so a migration's bytes must
//! never change once it merges: this test pins the checksum sqlx itself
//! computes for each one, from the same migrator the store uses. The baseline
//! schema replaced every migration before it once, before the first release
//! (§16, decision 165).

use std::fmt::Write as _;

use sqlx::migrate::{MigrationType, Migrator};

static MIGRATOR: Migrator = sqlx::migrate!("../../../migrations");

/// Each released migration: version, description and the hex SHA-384 checksum
/// sqlx records. Append-only: adding a migration means adding one line here,
/// in the same PR.
const PINNED: &[(i64, &str, &str)] = &[
    (
        1,
        "baseline",
        "b54dd9c2138812d3e5be0d0d4e122e55873392287d384113e3e1613d1d83eb2e10f718f4344cb4d64ea23cdbedb9585c",
    ),
    (
        2,
        "diverged epochs",
        "11ae64b79438522f0d89befccbd5fa12cf451e2d58c58e60103800c6ab104df0be92a9b23e17e9fe0df31823df6ff5fb",
    ),
    (
        3,
        "hub commands",
        "4f63e2e4ee9a81060c21e601d03ac0cc69ed5ee0e71cae64c9c65aa3aad6825fa82a097674cf2d167f101afd5228763a",
    ),
    (
        4,
        "plans last success",
        "a114c36e9d9ec26a848c79a7f8408b86d38a17fab23251577f011c2eeaf11e7a9db9f742985aa4605b6cb72f8fcf3b5c",
    ),
    (
        5,
        "machine version",
        "965335406e6609e8b66526ba3b4ff629bbc6b45123861f869277a9e8b160b3a565246e6b5b39f15472504f9a4883380c",
    ),
    (
        6,
        "owed trigger",
        "290793b69246b2f5d23c8b7dd3908974f30617e5d47f270756602f0641ba6aad7dc4db04308dcc853e78effc72e1bdad",
    ),
    (
        7,
        "maintenance schedule state",
        "9d3002f3887702ac2d1192166124550fd3c41292322a42fded8d4c4b2b38294beb71ba2e7ded42246cd4104377066a78",
    ),
    (
        8,
        "skipped runs",
        "723b018c78527bd7dd0c7eed5ee5a66e1d81e03d87bec3db6b6ae4f8b182190016b53f0e2f72c3009c1ba32d1c1fe2ea",
    ),
    (
        9,
        "sync skipped maintenance",
        "f365c77ebe41e9aac01a1ef0465408c46f741c8ade119b8bc3997452a9c1777092f0600c9bbb2fa5125304645a2b3ba5",
    ),
    (
        10,
        "operations by repository",
        "0e808ac00fe07237cbffc5953d7b214904339c3823bc478042e56e009999bcaced4c5cfc8943b5f5b2cbf0203893bbfe",
    ),
    (
        11,
        "skip reason restart",
        "09d968cc58512cb39e97145da024d699737814207729be8ed972e69c76cc6c3fcca362102e89b37e9d9d87a445c65142",
    ),
    (
        12,
        "report failure words",
        "5bdb364d587a600dd4ac245a39eae7a495b25bcfcdcf719b1b0d3148845d7a668b09bb47138164d5d854baa2a95dab79",
    ),
    (
        13,
        "plan overdue",
        "550a27b3595d053865c5e493165e79acb00c601c5dbd6adfc12fa17224e1ddaef5a1279d13791ddbb08ffa01bb497736",
    ),
    (
        14,
        "run logs",
        "9452a39eebe7bfe29e47aa5af407bc71e1e61873d44f7ca4631574645787ba42ec7792662678723a320f030f292ad477",
    ),
    (
        15,
        "repository reporters",
        "de6f5f691c5f1bc5206c85ac8917bfb7dec84d436cb9e198dcd17c6630aae5c0ab9dd0ecb8d3bf1bd130ae2b8c3b8246",
    ),
    (
        16,
        "machine verdicts",
        "40f4b39c3bda75260a66aef9055218b0f1fc8a4a0487baa8987f7ba133a94a9e2601a3158e88cdbdc27f31e03a783b01",
    ),
    (
        17,
        "machine hold after leaving",
        "b9a9da7cc1ee1208bed9eed23224a55df5f6ae3076a3fae4af1f165c09a6500c1996bbed5919be874a8eeb131872b5ff",
    ),
    (
        18,
        "ownership verdicts",
        "c52b78480a63d3c6d83d16853de71849547d3144345a4b0aec4382672971b5f8c71e19d8429baa01ac04dd0596a16569",
    ),
    (
        19,
        "machine old hub gone",
        "b456fc0c7c11257a077a363e8229b5ca16c06fb53c8506f8ef5f7ddf03399a27d66400009cad3b86552828cca3626ab7",
    ),
    (
        20,
        "hub old hubs gone",
        "24eae8916bf65985d2ec3e667949f537220f3540d42c9d61211407187ee7c4a2ed7938061aac5063baba8e2e5497d37f",
    ),
    (
        21,
        "hub holds after leaving",
        "074c1dbddeab44d551fcb510142fd65a53d3f2f5e3dbe8a5b887119a7de44e31c53f46c7103e8e4b3924b0ec4b6f2785",
    ),
    (
        22,
        "hub intake",
        "d9edf91d0998097ed5bb2947875329d15aab722b3416265a1a45f0525f1ec0d6d2fddbac7e9fffb765e1fd565c370617",
    ),
    (
        23,
        "machine bindings",
        "ddab4a234abf276f96673ed6d2817795e0ad56fe96fd2aaf75e7aae6edb7e848a833d20b6050df36d7ca19857101857b",
    ),
    (
        24,
        "index damage lookups",
        "cd27f530406f72ecffa35b29b9500e45dca5703f7a5f4cf46d941f6c898c0191f58593cf3a1d5743dc12a882592623c5",
    ),
    (
        25,
        "machine verdict refused at",
        "3b7dc68cc2610c14caa0c02be4a9d83b75c01a7d65002e84545f56e786309c784d7f7ac8126c6f0b880c08893032d5ce",
    ),
    (
        26,
        "deletion guard",
        "e2c8bd95e301da524e20387cb1819680ba8fa4dde17aab8edf8e0d2b14ba62b06b1c354ce79bfa3ff253be89c41fb271",
    ),
    (
        27,
        "pairing attempt",
        "a5b8cbb18b43e0ffd2d596ef413f42f337f472d85859deed70e440acc0ccd737a4f0e46bd948226d5985919dc068bbc9",
    ),
    (
        28,
        "packs missing lookups",
        "adcc0621dde4009a8073a56f61da2e1cb2e58f6994f6f3f8c78221619fe420daf2635038eec50f796548253a5a35f336",
    ),
    (
        29,
        "sync repository conditions",
        "666fc962937f694431376ca1ab9be9ab6c0fe9a3ebeeb9bde814227eab26651880a06027472e60ebace7808da3ed9f66",
    ),
    (
        30,
        "overdue told",
        "ec8b72e27c408b718c28213617f3fd689327389dedaf80597fda999decc4fc07a027a59af251e0aaf5816bd76435faf5",
    ),
    (
        31,
        "pairing summary",
        "a5e95b45300e623473d38d1125181988561b9ea23029c0f48aef49e131d6d6f8f2c7a84c10620805cba3e7da1736168f",
    ),
    (
        32,
        "restic judgments",
        "51d233a36b6c2a15c6a0421fc4e011b4e431986245f121418e046c353f9fa0b37c58a46f4f3c1b0caa03947a8b1c2003",
    ),
];

/// The migration's file name, as `sqlx::migrate!` reads it: sqlx turns the
/// name's underscores into the description's spaces.
fn file_name(version: i64, description: &str) -> String {
    format!(
        "migrations/{version:04}_{}.sql",
        description.replace(' ', "_")
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

#[test]
fn merged_migrations_are_append_only() {
    let mut problems = Vec::new();
    let actual: Vec<(i64, String, String)> = MIGRATOR
        .iter()
        .map(|m| (m.version, m.description.to_string(), hex(&m.checksum)))
        .collect();
    // Forward-only, one file per version: otherwise the version lookups below
    // could pass over a file.
    for migration in MIGRATOR.iter() {
        if migration.migration_type != MigrationType::Simple {
            problems.push(format!(
                "version {} is a reversible migration; this project's migrations are \
                 forward-only plain .sql files",
                migration.version
            ));
        }
        if MIGRATOR
            .iter()
            .filter(|m| m.version == migration.version)
            .count()
            > 1
        {
            problems.push(format!(
                "two migrations share version {}; give the newer one the next free number",
                migration.version
            ));
        }
    }

    for &(version, description, checksum) in PINNED {
        match actual.iter().find(|(v, _, _)| *v == version) {
            None => problems.push(format!(
                "{} is missing or renamed; merged \
                 migrations are append-only (add a new migration instead)",
                file_name(version, description)
            )),
            Some((_, d, _)) if d != description => problems.push(format!(
                "{} was renamed to {}; \
                 merged migrations are append-only (add a new migration instead)",
                file_name(version, description),
                file_name(version, d)
            )),
            Some((_, _, c)) if c != checksum => problems.push(format!(
                "{} changed (checksum {c}, pinned \
                 {checksum}); merged migrations are append-only (add a new migration instead)",
                file_name(version, description)
            )),
            Some(_) => {}
        }
    }
    for (version, description, checksum) in &actual {
        if !PINNED.iter().any(|(v, _, _)| v == version) {
            problems.push(format!(
                "{} is not listed in {}; add its line in \
                 the same PR (the list is append-only): ({version}, \"{description}\", \
                 \"{checksum}\"),",
                file_name(*version, description),
                file!()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
