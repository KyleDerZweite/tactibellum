// Short placement notes for the bundled roster. Matchup estimates live in counters.
const notes = new Map<string, string>([
  [
    "death-knell",
    "Give its ramping beams a lane with large targets. Pair it with chaff clear to keep the beams from resetting on small targets.",
  ],
  [
    "1",
    "Use Fortress as an anchor. Place cheaper units in front to draw the opening volleys away from it.",
  ],
  [
    "2",
    "Keep Marksmen behind a screen so they spend their slow shots on valuable targets. Stagger them across lanes.",
  ],
  [
    "3",
    "Give Vulcan time to reach a crowded lane. Bring separate damage for the heavy units that survive the sweep.",
  ],
  [
    "4",
    "Give Melting Point a clear path to large targets. Use chaff clear ahead of it so the beam can ramp up on one target.",
  ],
  [
    "5",
    "Place Rhino where its speed can split a fight. Keep it clear of prepared close-range anti-heavy units.",
  ],
  [
    "6",
    "Send Wasps into a lane with little anti-air. Use ground pressure to make the opponent split their response.",
  ],
  [
    "7",
    "Use Mustangs to clear light units on the ground and in the air. Keep them behind tougher bodies when the opponent has splash.",
  ],
  [
    "8",
    "Send Steel Balls toward durable targets with a screen ahead of them. Enemy chaff can reset their beam ramp.",
  ],
  [
    "9",
    "Stagger Fang squads so they cover more than one volley. Their slow approach can protect a second wave.",
  ],
  [
    "10",
    "Use Crawlers to draw shots early or redirect a lane from a flank. Separate squads against splash.",
  ],
  [
    "11",
    "Keep Overlord behind ground units until its opening salvo. Check both enemy range and air targeting before adding another.",
  ],
  [
    "12",
    "Place Stormcallers deep with a screen in front. Fast flanks and missile interception can cut into the extra time their range buys.",
  ],
  [
    "13",
    "Use Sledgehammers to hold a lane while a second line shoots. Spread them when the opponent fields heavy splash.",
  ],
  [
    "14",
    "Clear light targets before Hacker reaches an expensive target. Protect it with chaff and cover against air.",
  ],
  [
    "15",
    "Put Arclight behind a cheap screen and aim it at the enemy's early chaff wave. Add a separate answer to durable targets.",
  ],
  [
    "16",
    "Fire Phoenixes from behind a screen. Keep several squads from arriving together when enemy anti-air has splash.",
  ],
  [
    "17",
    "Keep War Factory alive long enough to use its production tech. Clear the space in front and screen it against sustained fire.",
  ],
  [
    "18",
    "Use Wraith close to the front when enemy units are bunched up. Check its approach against longer-range air fire.",
  ],
  [
    "19",
    "Aim Scorpion at a lane with several medium units. Clear Crawlers ahead of the shot and cover the air separately.",
  ],
  [
    "20",
    "Use Fire Badgers to clear the first wave at short range. Put longer-range damage behind them.",
  ],
  [
    "21",
    "Place Sabertooth where it can reach medium targets after the opening chaff wave has cleared.",
  ],
  [
    "22",
    "Use Typhoons behind a screen against mixed swarms. Bring a separate answer to high-HP targets.",
  ],
  [
    "23",
    "Give Sandworm a path through a flank or into a dense formation. Back it with an answer to aircraft.",
  ],
  [
    "24",
    "Let Tarantula hold the ground lane against small units while a back line covers heavy targets and air.",
  ],
  [
    "25",
    "Commit Phantom Rays where they can close on isolated units. A ground screen can pull fire away from their approach.",
  ],
  [
    "26",
    "Place Farseer behind a front line to exploit its reach. Check the tech loadout when building around its support.",
  ],
  [
    "27",
    "Use Raiden against clustered targets when a ground screen can protect its approach. Cover the lane against long-range anti-air.",
  ],
  [
    "28",
    "Use Hounds against early light waves. Spread them when the enemy has splash and cover them against air.",
  ],
  [
    "29",
    "Screen Abyss against sustained anti-air. Aim its high-cost purchase at a lane it can influence for several rounds.",
  ],
  [
    "30",
    "Use Void Eyes for cheap concentrated ground damage. Clear chaff before their slow volleys and cover the air.",
  ],
  [
    "31",
    "Build Vortex into a screened ground line. Avoid putting the entire line within one enemy splash pattern.",
  ],
  [
    "32",
    "Use Centurion behind chaff and direct its fire toward medium targets. Clear the screen ahead of it first.",
  ],
  [
    "2002",
    "Anchor Mountain in a lane with room for its footprint. Supply a separate screen and air cover.",
  ],
]);

export function unitStrategy(unitId: string) {
  return notes.get(unitId);
}
