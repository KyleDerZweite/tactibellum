//! Map the exported game tables onto the bundled catalog schema.

use crate::Result;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    io::{BufReader, Write},
    path::Path,
};

type Rows<'a> = BTreeMap<u64, &'a Value>;

fn read(path: &Path) -> Result<Value> {
    serde_json::from_reader(BufReader::new(File::open(path)?))
        .map_err(|error| format!("{}: {error}", path.display()).into())
}

fn structure(root: &Path, path: &str) -> Result<Value> {
    let mut object = read(&root.join(path))?;
    object
        .as_object_mut()
        .and_then(|object| object.remove("m_Structure"))
        .filter(Value::is_object)
        .ok_or_else(|| format!("{path} has no m_Structure").into())
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Array(values) => values.first().map_or(0.0, number),
        Value::Object(_) => value["m_rawValue"].as_f64().unwrap_or_default() / 4_294_967_296.0,
        _ => value.as_f64().unwrap_or_default(),
    }
}

// The catalog schema has one value for all ranks. A changing rank list
// cannot be represented as a flat adjustment.
fn flat(value: &Value) -> Option<f64> {
    let first = number(value);
    list(value)
        .iter()
        .all(|value| number(value) == first)
        .then_some(first)
}

fn grid(value: &Value, step: f64) -> f64 {
    (number(value) * step).round() / step
}

fn rows<'a>(values: impl IntoIterator<Item = &'a Value>) -> Rows<'a> {
    values
        .into_iter()
        .filter_map(|row| Some((row["id"].as_u64()?, row)))
        .collect()
}

fn group(value: &Value) -> Rows<'_> {
    rows(
        value
            .as_object()
            .into_iter()
            .flat_map(Map::values)
            .flat_map(list),
    )
}

fn ids(value: &Value) -> impl Iterator<Item = u64> {
    list(value).iter().filter_map(Value::as_u64)
}

fn find<'a>(table: &Rows<'a>, id: u64, name: &str) -> Result<&'a Value> {
    table
        .get(&id)
        .copied()
        .ok_or_else(|| format!("{name} has no row {id}").into())
}

fn required_id(value: &Value, field: &str) -> Result<u64> {
    value[field]
        .as_u64()
        .ok_or_else(|| format!("row {} has no numeric {field}", value["id"]).into())
}

fn boolean(value: &Value) -> bool {
    value.as_bool().unwrap_or(false)
}

fn standard(row: &Value) -> bool {
    list(&row["limitedScene"]).is_empty() || ids(&row["limitedScene"]).any(|scene| scene == 1)
}

struct Names<'a> {
    by_text: HashMap<(u64, &'a str), &'a str>,
    by_term: HashMap<&'a str, &'a str>,
}

impl<'a> Names<'a> {
    fn new(source: &'a Value) -> Result<Self> {
        let languages = list(&source["mLanguages"]);
        let position = |name| {
            languages
                .iter()
                .position(|row| row["Name"] == name)
                .ok_or_else(|| format!("language source has no {name}"))
        };
        let english = position("English")?;
        let chinese = position("简体中文")?;
        let mut names = Self {
            by_text: HashMap::new(),
            by_term: HashMap::new(),
        };
        for term in list(&source["mTerms"]) {
            let Some(key) = term["Term"].as_str() else {
                continue;
            };
            let Some(en) = term["Languages"][english]
                .as_str()
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            names.by_term.insert(key, en);
            if let Some((_, id)) = key
                .strip_prefix("ConfigData/")
                .and_then(|key| key.split_once("/name_"))
                && let (Ok(id), Some(zh)) = (id.parse(), term["Languages"][chinese].as_str())
            {
                names.by_text.insert((id, zh), en);
            }
        }
        Ok(names)
    }

    fn name(&self, row: &Value, kind: &str) -> String {
        let id = row["id"].as_u64().expect("indexed row has an ID");
        self.by_term
            .get(format!("ConfigData/{kind}/name_{id}").as_str())
            .copied()
            .or_else(|| self.by_text.get(&(id, row["name"].as_str()?)).copied())
            .map_or_else(|| format!("{kind} #{id}"), str::to_owned)
    }
}

fn nonzero(target: &mut Map<String, Value>, key: &str, value: f64) {
    if value != 0.0 {
        target.insert(key.into(), json!(value));
    }
}

fn modifier(row: &Value) -> Option<Map<String, Value>> {
    let mut result = Map::new();
    let hp = flat(&row["lifeChangeRate"])?;
    let damage = if boolean(&row["mainSkillEffect"]) {
        flat(&row["damageChangeRate"])?
    } else {
        0.0
    };
    if hp < 0.0 || damage < 0.0 {
        return None;
    }
    nonzero(&mut result, "hpRate", hp);
    nonzero(&mut result, "damageRate", damage);
    let armor = list(&row["reduceDamageValue"]);
    if let Some(first) = armor
        .first()
        .and_then(Value::as_u64)
        .filter(|first| *first > 0)
        && armor
            .iter()
            .zip(1..)
            .all(|(value, level)| value.as_u64() == first.checked_mul(level))
    {
        result.insert("armorPerLevel".into(), json!(first));
    }
    Some(result)
}

fn tech(row: &Value, name: String, previous: &Value) -> Value {
    let mut stats = Map::new();
    if boolean(&row["mainSkillEffect"])
        && flat(&row["attackRangeChangeRate"]) == Some(0.0)
        && let Some(range) = flat(&row["attackRangeChangeValue"])
    {
        nonzero(&mut stats, "range", range);
    }
    if let Some(speed) = flat(&row["speedChangeValue"]) {
        nonzero(&mut stats, "speed", speed);
    }
    let mut result = json!({
        "name": name,
        "cost": row["supply"],
        "statModifiers": stats,
        "addedRoles": list(&previous["addedRoles"]),
    });
    if let Some(combat) = modifier(row)
        && (!combat.is_empty() || name == "Range Enhancement")
    {
        result["combatModifier"] = Value::Object(combat);
    }
    result
}

/// Every numeric effect the game stores for a technology, indexed by rank. A single entry
/// applies to all ranks. Rates are fractions, for example 0.5 for +50 %.
fn tech_effect(row: &Value, splash_field: &str) -> Map<String, Value> {
    let fields = [
        ("hpRate", "lifeChangeRate"),
        ("damageRate", "damageChangeRate"),
        ("intervalRate", "attackIntervalChangeRate"),
        ("intervalSeconds", "attackIntervalChangeValue"),
        ("range", "attackRangeChangeValue"),
        ("speed", "speedChangeValue"),
        ("splashRadius", splash_field),
        ("projectiles", "countIncrease"),
        ("armor", "reduceDamageValue"),
    ];
    let mut effect = Map::new();
    for (name, field) in fields {
        let values: Vec<_> = list(&row[field])
            .iter()
            .map(|value| grid(value, 10_000.0))
            .collect();
        if values.iter().any(|value| *value != 0.0) {
            effect.insert(name.into(), json!(values));
        }
    }
    effect
}

/// Full-damage hits per attack over all weapons of one unit. Beams have none, because their
/// damage changes while they fire, and neither does the Hacker's control beam.
fn shots(skill: &Value) -> Option<u64> {
    if !list(&skill["damageMultiplier"]).is_empty()
        || !skill["sweepTimes"].is_null()
        || !skill["prepareAttackCount"].is_null()
    {
        return None;
    }
    let projectiles = skill["projectileCount"].as_u64().unwrap_or(1).max(1);
    let volleys = if skill["weaponMode"] == 0 {
        1
    } else {
        let per_skill = skill["weaponCountPerSkill"].as_u64().unwrap_or(1).max(1);
        (list(&skill["weapons"]).len() as u64 / per_skill).max(1)
    };
    Some(projectiles * volleys)
}

fn attack(mech: &Value, skill: &Value, interval: f64) -> Option<Value> {
    // The domain attack models one stationary weapon. Keep independent and
    // simultaneous weapon groups in the per-weapon reference.
    if skill["weaponMode"] != 0
        || skill["weaponCountPerSkill"] != 1
        || !list(&skill["weapons"])
            .iter()
            .all(|weapon| weapon["skillID"] == skill["runtimeSkillID"])
        || !skill["sweepTimes"].is_null()
        || !skill["prepareAttackCount"].is_null()
        || !skill["createCountPerTime"].is_null()
        || number(&mech["damage"]) <= 0.0
        || interval <= 0.0
    {
        return None;
    }
    let mut value = json!({"damage": mech["damage"], "intervalSeconds": interval});
    if skill["projectileCount"]
        .as_u64()
        .is_some_and(|count| count > 1)
    {
        value["burst"] = json!({
            "hits": skill["projectileCount"],
            "spacingSeconds": grid(&skill["projectileDuration"], 2000.0),
        });
    }
    if !list(&skill["damageMultiplier"]).is_empty() {
        let ramp: Vec<_> = list(&skill["damageMultiplier"])
            .iter()
            .map(|value| grid(value, 100_000_000_000.0))
            .collect();
        value["rampMultipliers"] = json!(ramp);
    }
    Some(value)
}

fn entry(row: &Value, names: &Names<'_>, kind: &str, cost: Option<f64>) -> Value {
    json!({"name": names.name(row, kind), "cost": cost})
}

/// Each tier represents a supply band, including the 500-supply Overlord in tier 400.
fn tier(cost: f64) -> u16 {
    [800, 400, 300, 200, 100]
        .into_iter()
        .find(|tier| cost >= f64::from(*tier))
        .unwrap_or(100)
}

fn level_rule(config: &Value) -> Result<&'static str> {
    let levels = rows(list(&config["attributeUpgradeDatas"]));
    for rank in 1..=9 {
        let row = find(&levels, rank, "attributeUpgradeDatas")?;
        if row["level"].as_u64() != Some(rank)
            || number(&row["lifeRating"]) != rank as f64
            || number(&row["damageRating"]) != rank as f64
        {
            return Err(
                format!("level {rank} does not match the catalog's linear level rule").into(),
            );
        }
    }
    Ok("linear-1-to-9")
}

fn units(
    root: &Path,
    config: &Value,
    names: &Names<'_>,
    previous: &Value,
) -> Result<(Map<String, Value>, Map<String, Value>)> {
    let level_rule = level_rule(config)?;
    let mechs = rows(list(&config["mechDatas"]));
    let levels = rows(list(&config["mechExpDatas"]));
    let skills = structure(root, "level0/MechSkillGroupData.json")?;
    let skills = group(&skills);
    let technologies = structure(root, "level0/TechnologyGroupData.json")?;
    // High-Explosive Ammo keeps its splash bonus in the plain range field.
    let splash_techs = rows(list(&technologies["splashTechnologies"]));
    let technologies = group(&technologies);
    let mut units = Map::new();
    let mut references = Map::new();
    for (id, card) in rows(list(&config["cardDatas"])) {
        // Death Knell is marked special but is present in replays.
        if !standard(card)
            || boolean(&card["isTestUnit"])
            || (card["specialUnit"] != 0 && id != 2001)
        {
            continue;
        }
        let mech = find(&mechs, required_id(card, "mechID")?, "mechDatas")?;
        let level = find(&levels, id, "mechExpDatas")?;
        let skill = find(
            &skills,
            required_id(mech, "mainSkillID")?,
            "MechSkillGroupData",
        )?;
        let key = id.to_string();
        let prior = &previous["units"][&key];
        let mut techs = Map::new();
        let mut effects = Map::new();
        for tech_id in ids(&card["technologies"]).collect::<BTreeSet<_>>() {
            let row = find(&technologies, tech_id, "TechnologyGroupData")?;
            let tech_key = tech_id.to_string();
            let value = tech(
                row,
                names.name(row, "TechnologyData"),
                &prior["techs"][&tech_key],
            );
            techs.insert(tech_key.clone(), value);
            let splash_field = if splash_techs.contains_key(&tech_id) {
                "range"
            } else {
                "splashRangeChangeValue"
            };
            let effect = tech_effect(row, splash_field);
            if !effect.is_empty() {
                effects.insert(tech_key, Value::Object(effect));
            }
        }
        let interval = grid(&skill["attackDuration"], 2000.0);
        let mut combat = json!({"hp": mech["life"], "levelRule": level_rule});
        if let Some(attack) = attack(mech, skill, interval) {
            combat["attack"] = attack;
        }
        let footprint = &card["cardBaseSize"];
        units.insert(key.clone(), json!({
            "id": key,
            "name": names.name(mech, "MechData"),
            "cost": card["baseMoney"],
            "unlockCost": number(&card["unlockPrice"]),
            "tier": tier(number(&card["baseMoney"])),
            "footprint": {"width": grid(&footprint["x"], 1000.0), "height": grid(&footprint["y"], 1000.0)},
            "range": grid(&skill["attackRange"], 1000.0),
            "speed": mech["moveSpeed"],
            "isAir": mech["isFly"],
            "canTargetAir": skill["canAttackAir"],
            "canTargetGround": skill["canAttackGround"],
            "roles": list(&prior["roles"]),
            "techs": techs,
            "combat": combat,
        }));
        let xp = (2..=9)
            .map(|rank| required_id(level, &format!("upgradeLv{rank}")))
            .collect::<Result<Vec<_>>>()?;
        references.insert(
            key,
            json!({
                "members": card["mechCount"],
                "rotationSpeed": grid(&mech["rotateSpeed"], 1000.0),
                "damage": mech["damage"],
                "shots": shots(skill),
                "intervalSeconds": interval,
                "splashRadius": grid(&skill["splashRange"], 1000.0),
                "upgradeXp": xp,
                "upgradeCost": level["upgradeSupplyLv2"],
                "techEffects": effects,
            }),
        );
    }
    Ok((units, references))
}

fn entries(root: &Path, config: &Value, names: &Names<'_>) -> Result<Value> {
    let blueprint_rows = rows(list(&config["blueprints"]));
    let map_rows = rows(list(&config["matchSettings"]));
    let standard_map = find(&map_rows, 1001, "matchSettings")?;
    let mut blueprint_ids = BTreeSet::new();
    for id in ids(&standard_map["blueprints"]) {
        let row = find(&blueprint_rows, id, "blueprints")?;
        if number(&row["researchTime"]) == 0.0 {
            blueprint_ids.insert(id);
        }
    }
    let mut pending = blueprint_ids.clone();
    while let Some(id) = pending.pop_first() {
        let row = find(&blueprint_rows, id, "blueprints")?;
        if let Some(next) = row["nextID"].as_u64().filter(|next| *next != 0)
            && blueprint_ids.insert(next)
        {
            pending.insert(next);
        }
    }

    let mut spell_grants = BTreeSet::from([900003, 1000002, 1200006]);
    let mut officer_grants = BTreeSet::new();
    let mut item_grants = BTreeSet::from([1305024]);
    let mut blueprints = Map::new();
    for id in blueprint_ids {
        let row = find(&blueprint_rows, id, "blueprints")?;
        let granted = required_id(row, "mapID")?;
        if row["bpType"] == 1 {
            officer_grants.insert(granted);
        } else {
            spell_grants.insert(granted);
        }
        blueprints.insert(
            id.to_string(),
            entry(row, names, "BlueprintData", Some(number(&row["supply"]))),
        );
    }
    for pool in list(&config["unitReinforceRoundPool"])
        .iter()
        .filter(|row| standard(row))
    {
        officer_grants.extend(ids(&pool["supplyReinforceID"]));
    }
    let prices: BTreeMap<_, _> = list(&config["reinforceItemPrices"])
        .iter()
        .filter_map(|row| Some((row["level"].as_u64()?, number(&row["price"]))))
        .collect();
    let price = |row: &Value| -> Result<f64> {
        let supply = number(&row["supply"]);
        if supply >= 0.0 {
            Ok(supply)
        } else {
            prices
                .get(&required_id(row, "level")?)
                .copied()
                .ok_or_else(|| format!("missing reinforcement price for row {}", row["id"]).into())
        }
    };

    let mut specialists = Map::new();
    for (id, row) in rows(list(&config["officerDatas"])) {
        let dealt = standard(row) && row["scope"] == 1;
        let opening = standard(row) && row["scope"] == 2;
        if dealt || opening || officer_grants.contains(&id) {
            spell_grants.extend(ids(&row["commanderSkillIds"]));
            item_grants.extend(ids(&row["equipmentIds"]));
            let mut specialist = entry(
                row,
                names,
                "OfficerData",
                dealt.then(|| price(row)).transpose()?,
            );
            if opening
                && !boolean(&row["isTestData"])
                && let Some(hp) = row["reactorCore"]
                    .as_i64()
                    .and_then(|hp| i32::try_from(hp).ok())
            {
                specialist["reactorHpModifier"] = json!(hp);
            }
            specialists.insert(id.to_string(), specialist);
        }
    }

    let mut starter_packs = Map::new();
    for (id, row) in rows(list(&config["advanceTeamDatas"])) {
        if standard(row) && !boolean(&row["isTestData"]) {
            starter_packs.insert(
                id.to_string(),
                json!({"reactorHpModifier": row["reactorCore"], "units": row["units"]}),
            );
        }
    }

    let mut spells = Map::new();
    let mut items = Map::new();
    for (file, kind, grants, target) in [
        (
            "CommanderSkillGroupData",
            "CommanderSkillData",
            spell_grants,
            &mut spells,
        ),
        (
            "EquipmentGroupData",
            "EquipmentData",
            item_grants,
            &mut items,
        ),
    ] {
        let group_data = structure(root, &format!("level0/{file}.json"))?;
        for (id, row) in group(&group_data) {
            let dealt = standard(row) && row["scope"] == 1 && !boolean(&row["isTestData"]);
            if !dealt && !grants.contains(&id) {
                continue;
            }
            // Replay-observed reinforcement variants still publish their own price.
            let priced = dealt || matches!(id, 900003 | 1000002 | 1200006 | 1305024);
            let mut value = entry(row, names, kind, priced.then(|| price(row)).transpose()?);
            if kind == "EquipmentData"
                && let Some(combat) = modifier(row)
                && !combat.is_empty()
            {
                value["combatModifier"] = Value::Object(combat);
            }
            if kind == "CommanderSkillData" {
                spell_effect(row, &mut value);
            }
            target.insert(id.to_string(), value);
        }
    }

    let device_group = structure(root, "level0/ContraptionGroupData.json")?;
    let device_rows = group(&device_group);
    let mut devices = Map::new();
    for id in [10001, 20001, 30001] {
        let row = find(&device_rows, id, "ContraptionGroupData")?;
        let mut value = entry(row, names, "ContraptionData", Some(number(&row["supply"])));
        device_effect(row, &mut value);
        devices.insert(id.to_string(), value);
    }
    let tower_rows = rows(list(&config["energyTowerSkillDatas"]));
    let mut towers = Map::new();
    for id in ids(&standard_map["energyTowerSkills"]) {
        let row = find(&tower_rows, id, "energyTowerSkillDatas")?;
        towers.insert(
            id.to_string(),
            entry(
                row,
                names,
                "EnergyTowerSkillData",
                Some(number(&row["supply"])),
            ),
        );
    }
    Ok(json!({
        "spells": spells, "specialists": specialists, "starterPacks": starter_packs, "items": items,
        "devices": devices, "towers": towers, "blueprints": blueprints,
    }))
}

/// Copy damage, area and duration from a commander skill row. `effectRangeType` 1 marks a drawn
/// line, where `subEffectRange` is the width. Other skills act inside one `effectRange` circle.
fn spell_effect(row: &Value, value: &mut Value) {
    let line = number(&row["effectRangeType"]) == 1.0;
    let range = number(&row["effectRange"]);
    let damage = number(&row["subEffectDamage"]);
    if line {
        value["lineWidth"] = json!(number(&row["subEffectRange"]));
    }
    if damage > 0.0 {
        value["damage"] = json!(damage);
        value["hits"] = json!(number(&row["subEffectCount"]).max(1.0));
        value[if line { "effectRadius" } else { "splashRadius" }] = json!(range);
    } else if line {
        value["effectDuration"] = json!(number(&row["effectDuration"]));
    }
    let energy = number(&row["energy"]);
    if energy > 0.0 {
        value["energy"] = json!(energy);
        value["effectRadius"] = json!(range);
    }
}

/// Copy the effect fields of the three buildable devices: shield, mine and interceptor.
fn device_effect(row: &Value, value: &mut Value) {
    let fields: &[(&str, &str)] = if row.get("radiusRangeMax").is_some() {
        &[
            ("rangeMin", "radiusRangeMin"),
            ("rangeMax", "radiusRangeMax"),
            ("maxLife", "maxLife"),
        ]
    } else if row.get("energy").is_some() {
        &[("effectRadius", "range"), ("energy", "energy")]
    } else {
        &[
            ("damage", "damage"),
            ("splashRadius", "damageRange"),
            ("triggerRange", "range"),
        ]
    };
    for (field, key) in fields {
        value[*field] = json!(number(&row[*key]));
    }
}

// Preserve integral costs and dimensions as JSON integers and compare them
// consistently with catalogs produced by older versions of the generator.
fn normalize_numbers(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(normalize_numbers),
        Value::Object(values) => values.values_mut().for_each(normalize_numbers),
        Value::Number(number) if number.is_f64() => {
            if let Some(real) = number.as_f64()
                && real.fract() == 0.0
                && real.abs() < (1_i64 << 53) as f64
            {
                *number = (real as i64).into();
            }
        }
        _ => {}
    }
}

fn report(label: &str, old: &Value, new: &Value) {
    let keys = |value: &Value| -> BTreeSet<u64> {
        value
            .as_object()
            .into_iter()
            .flat_map(Map::keys)
            .filter_map(|key| key.parse().ok())
            .collect()
    };
    let before = keys(old);
    let after = keys(new);
    let added: Vec<_> = after.difference(&before).collect();
    let removed: Vec<_> = before.difference(&after).collect();
    let changed: Vec<_> = before
        .intersection(&after)
        .filter(|id| old[id.to_string()] != new[id.to_string()])
        .collect();
    if !(added.is_empty() && removed.is_empty() && changed.is_empty()) {
        println!("{label}: added {added:?}, removed {removed:?}, changed {changed:?}");
    }
}

fn write(path: &Path, value: &Value) -> Result<()> {
    let directory = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(&mut temporary, value)?;
    writeln!(temporary)?;
    temporary.persist(path)?;
    Ok(())
}

pub(crate) fn run(root: &Path, prior: &Path, output: &Path, reference: &Path) -> Result<()> {
    let version_pattern = regex::Regex::new(r"^[0-9]+(?:\.[0-9]+){4}$")?;
    let manifest = root.join("manifest.json");
    let version = if manifest.is_file() {
        read(&manifest)?["version"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    } else {
        // Earlier exports identified the game build through their directory name.
        root.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned()
    };
    if !version_pattern.is_match(&version) {
        return Err(format!("invalid export build version {version:?}").into());
    }
    let mut previous = read(prior)?;
    normalize_numbers(&mut previous);
    let config = structure(root, "config-data-container.json")?;
    let localization = structure(root, "resources/LanguageSourceAsset.json")?;
    let names = Names::new(&localization["mSource"])?;
    let (units, references) = units(root, &config, &names, &previous)?;
    if units.is_empty() {
        return Err("export has no catalog units".into());
    }
    let entries = entries(root, &config, &names)?;
    let mut result = json!({
        "version": version,
        "notes": [
            format!("The catalog covers {} units for build {version}.", units.len()),
            "Unit prices are base supply before discounts. Tier groups units for analysis. Overlord belongs to tier 400.",
            "Footprints approximate formation occupancy in metres. Height is board depth.",
            "Range, speed, domain and targeting describe the unmodified unit and its main attack. Other weapons and technologies can change range and targeting.",
            "Roles and addedRoles are Tactibellum heuristics. statModifiers records verified flat range and speed additions.",
            "Tech costs are base supply before the surcharge for previously researched techs. A null acquisition cost indicates no reinforcement price is recorded for that entry.",
            "Specialists includes opening specialists and officer cards. Spell and item costs represent reinforcement acquisition when applicable. Devices, tower skills and blueprints use action IDs and base supply costs.",
            "Combat HP and damage are per member at level 1. Attack covers main weapons that fit the stationary attack model. Combat modifiers record direct, nonnegative rates that are constant across ranks and linear armor. Rates use the game's Q32.32 values."
        ],
        "units": units,
    });
    result
        .as_object_mut()
        .expect("catalog is an object")
        .extend(entries.as_object().expect("entries are an object").clone());
    let mut references = json!({"units": references});
    normalize_numbers(&mut references);
    normalize_numbers(&mut result);
    write(reference, &references)?;
    write(output, &result)?;
    println!(
        "{} → {version}",
        previous["version"].as_str().unwrap_or("unknown")
    );
    for category in [
        "units",
        "spells",
        "specialists",
        "items",
        "devices",
        "towers",
        "blueprints",
    ] {
        report(category, &previous[category], &result[category]);
    }
    for id in units.keys() {
        report(
            &format!("unit {id} techs"),
            &previous["units"][id]["techs"],
            &result["units"][id]["techs"],
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spell_effects_follow_the_drawn_shape() {
        let effect = |row: Value| {
            let mut value = json!({});
            spell_effect(&row, &mut value);
            normalize_numbers(&mut value);
            value
        };
        assert_eq!(
            effect(json!({"effectRange": 40, "subEffectDamage": 3000, "subEffectCount": 0})),
            json!({"damage": 3000, "hits": 1, "splashRadius": 40})
        );
        assert_eq!(
            effect(
                json!({"effectRangeType": 1, "effectRange": 180, "subEffectRange": 20,
                "subEffectDamage": 2400, "subEffectCount": 60})
            ),
            json!({"damage": 2400, "hits": 60, "effectRadius": 180, "lineWidth": 20})
        );
        assert_eq!(
            effect(
                json!({"effectRangeType": 1, "effectRange": 105, "subEffectRange": 30,
                "effectDuration": 2})
            ),
            json!({"lineWidth": 30, "effectDuration": 2})
        );
        assert_eq!(
            effect(json!({"effectRange": 70, "energy": 50000})),
            json!({"energy": 50000, "effectRadius": 70})
        );
        assert_eq!(effect(json!({"effectRange": 90})), json!({}));
    }

    #[test]
    fn tech_effects_keep_ranks_and_skip_zero_fields() {
        let raw = |value: f64| json!({"m_rawValue": value * 4_294_967_296.0});
        let mut effect = Value::Object(tech_effect(
            &json!({"lifeChangeRate": [raw(0.5)], "damageChangeRate": [raw(0.0)],
                "reduceDamageValue": [60, 120], "splashRangeChangeValue": [raw(-2.0)]}),
            "splashRangeChangeValue",
        ));
        normalize_numbers(&mut effect);
        assert_eq!(
            effect,
            json!({"hpRate": [0.5], "armor": [60, 120], "splashRadius": [-2]})
        );
    }

    #[test]
    fn shots_count_projectiles_and_independent_weapons() {
        let weapons = json!([{}, {}, {}, {}]);
        let one = json!({"weaponMode": 0, "weaponCountPerSkill": 2, "projectileCount": 4,
            "weapons": weapons});
        let all = json!({"weaponMode": 2, "weaponCountPerSkill": 1, "projectileCount": 1,
            "weapons": weapons});
        let beam = json!({"weaponMode": 0, "damageMultiplier": [1, 2]});
        assert_eq!(
            (shots(&one), shots(&all), shots(&beam)),
            (Some(4), Some(4), None)
        );
    }

    #[test]
    fn device_effects_use_the_exported_field_names() {
        let effect = |row: Value| {
            let mut value = json!({});
            device_effect(&row, &mut value);
            normalize_numbers(&mut value);
            value
        };
        assert_eq!(
            effect(json!({"range": 70, "energy": 40000})),
            json!({"effectRadius": 70, "energy": 40000})
        );
        assert_eq!(
            effect(json!({"range": 120, "damageRange": 40, "damage": 5000, "maxLife": 327900})),
            json!({"damage": 5000, "splashRadius": 40, "triggerRange": 120})
        );
        assert_eq!(
            effect(json!({"radiusRangeMin": 25, "radiusRangeMax": 150, "maxLife": 4000})),
            json!({"rangeMin": 25, "rangeMax": 150, "maxLife": 4000})
        );
    }
}
