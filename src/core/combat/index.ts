import { maxUnitLevel, type PatchData } from "../contracts/patch";

export interface CombatSelection {
  unitId: string;
  level: number;
  techIds: readonly string[];
  itemIds?: readonly string[];
  itemId?: string;
}

const assumptions = [
  "One stationary member attacks one full-health member already in range. Every main-weapon hit lands.",
  "The first impact occurs at zero seconds. Later hits use nominal cycle and burst intervals. Beam damage ramps while the target stays locked.",
  "Only selected unit techs and items are considered. Squad fire, secondary weapons, allies, officers and battlefield effects are excluded.",
] as const;

function resolve(
  patch: PatchData,
  input: CombatSelection,
  role: string,
  reasons: string[],
) {
  const unit = Object.hasOwn(patch.units, input.unitId)
    ? patch.units[input.unitId]
    : undefined;
  if (!unit?.combat)
    reasons.push(`${role}: no verified combat stats for unit ${input.unitId}.`);
  if (
    !Number.isInteger(input.level) ||
    input.level < 1 ||
    input.level > maxUnitLevel
  )
    reasons.push(
      `${role}: level must be an integer between 1 and ${maxUnitLevel}.`,
    );

  let hpRate = 0;
  let damageRate = 0;
  let armorPerLevel = 0;
  const items = [
    ...(input.itemIds ?? []),
    ...(input.itemId ? [input.itemId] : []),
  ];
  for (const [kind, ids, catalog] of [
    ["tech", input.techIds, unit?.techs ?? {}],
    ["item", items, patch.items],
  ] as const) {
    if (new Set(ids).size !== ids.length)
      reasons.push(`${role}: duplicate ${kind} selection.`);
    for (const id of new Set(ids)) {
      const entry = Object.hasOwn(catalog, id) ? catalog[id] : undefined;
      if (!entry?.combatModifier) {
        reasons.push(
          `${role}: unmodeled ${kind} ${entry?.name ?? id} (${id}).`,
        );
        continue;
      }
      hpRate += entry.combatModifier.hpRate ?? 0;
      armorPerLevel += entry.combatModifier.armorPerLevel ?? 0;
      damageRate += entry.combatModifier.damageRate ?? 0;
    }
  }
  return { unit, hpRate, damageRate, armorPerLevel };
}

export function calculateBreakpoint(
  patch: PatchData,
  attacker: CombatSelection,
  target: CombatSelection,
) {
  const reasons: string[] = [];
  const offense = resolve(patch, attacker, "Attacker", reasons);
  const defense = resolve(patch, target, "Target", reasons);
  const attack = offense.unit?.combat?.attack;
  const body = defense.unit?.combat;
  if (offense.unit?.combat && !attack)
    reasons.push("The main attack has no supported stationary model.");
  if (
    offense.unit &&
    defense.unit &&
    !(defense.unit.isAir
      ? offense.unit.canTargetAir
      : offense.unit.canTargetGround)
  )
    reasons.push("The main attack cannot target this unit's domain.");
  const context = { assumptions };
  if (reasons.length || !attack || !body)
    return { status: "unavailable" as const, reasons, ...context };
  const hp = Math.floor(body.hp * target.level * (1 + defense.hpRate));
  const reduction = defense.armorPerLevel * target.level;
  const baseDamage = attack.damage * attacker.level;
  const damageAt = (multiplier: number) => {
    const amount = Math.floor(
      Math.floor(baseDamage * multiplier) * (1 + offense.damageRate),
    );
    return amount > 0 ? Math.max(1, amount - reduction) : 0;
  };
  const ramp = attack.rampMultipliers ?? [1];
  const damage = damageAt(ramp[0]);
  let remaining = hp;
  let hits = 0;
  for (const multiplier of ramp.slice(0, -1)) {
    if (remaining <= 0) break;
    remaining -= damageAt(multiplier);
    hits++;
  }
  if (remaining > 0) {
    const steadyDamage = damageAt(ramp.at(-1) ?? 1);
    if (steadyDamage === 0)
      return {
        status: "unavailable" as const,
        reasons: ["The main attack deals no damage."],
        ...context,
      };
    hits += Math.ceil(remaining / steadyDamage);
  }
  const burstHits = attack.burst?.hits ?? 1;
  const ttkSeconds =
    Math.floor((hits - 1) / burstHits) * attack.intervalSeconds +
    ((hits - 1) % burstHits) * (attack.burst?.spacingSeconds ?? 0);
  return {
    status: "available" as const,
    hits,
    oneHit: hits === 1,
    ttkSeconds,
    hp,
    damage,
    intervalSeconds: attack.intervalSeconds,
    ...context,
  };
}
