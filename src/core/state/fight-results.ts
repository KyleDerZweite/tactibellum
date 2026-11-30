import { replayActionType, type RawReplay } from "../parser";
import { index, list, node, string } from "../parser/xml-fields";

function fightResult(value: unknown) {
  switch (string(value)) {
    case "Win":
      return "win";
    case "Lose":
      return "loss";
    case "Deuce":
      return "draw";
  }
}

export function readFightResults(raw: RawReplay) {
  const [first, second] = raw.players;
  const results = new Map<number, Record<string, "win" | "loss" | "draw">>();
  if (raw.players.length !== 2 || string(raw.battleInfo.MatchMode) !== "VS_1_1")
    return { results };

  const lastRound = raw.roundNumbers.at(-1);
  const rounds = [first, second].map(
    (player) =>
      new Map(player.rounds.map((round) => [round.roundNumber, round])),
  );
  const conceded = rounds.map((records) => {
    const action = records
      .get(lastRound ?? 0)
      ?.actions.find(({ sourceType }) => {
        const type = replayActionType(sourceType);
        return type === "PAD_GiveUp" || type === "PAD_FinishDeploy";
      });
    return replayActionType(action?.sourceType ?? "") === "PAD_GiveUp";
  });
  const build = index(raw.version?.split(".").at(-1));
  if (build === undefined) return { results };
  const modern = build >= 2340;
  const history = rounds.map((records) => {
    for (const { checkpoint } of records.values()) {
      const entries = list(node(checkpoint?.roundFightResult).FightResultType);
      if (entries.length) return entries;
    }
    return [];
  });

  for (const round of raw.roundNumbers) {
    if (round === 0 || (round === lastRound && conceded.some(Boolean)))
      continue;
    if (!rounds.every((records) => records.has(round))) continue;
    const [a, b] = rounds.map((records, player) =>
      fightResult(
        modern
          ? history[player][round - 1]
          : records.get(round + 1)?.checkpoint?.preRoundFightResult,
      ),
    );
    if (a && b && (a === "draw" ? b === "draw" : a !== b && b !== "draw"))
      results.set(round, { [first.id]: a, [second.id]: b });
  }

  return {
    results,
    winnerPlayerId:
      conceded[0] && !conceded[1]
        ? second.id
        : conceded[1] && !conceded[0]
          ? first.id
          : undefined,
  };
}
