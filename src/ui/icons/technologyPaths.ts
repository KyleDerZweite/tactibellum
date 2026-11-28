// Each group uses the icon for the upgrade's primary visible effect.
const families = [
  [
    "M-6 -6h12v6q0 5-6 8-6-3-6-8Z M-3 0l2 2 4-4",
    ["Accumulator Shield", "Barrier", "Energy Shield", "Portable Shield"],
  ],
  [
    "M-8 -4l8-4 8 4-8 4Z M-8 0l8 4 8-4M-8 4l8 4 8-4",
    [
      "Armor Enhancement",
      "Emergency Armor",
      "Mountain Plating",
      "Power Armor",
      "Reactive Armor",
      "Electromagnetic Armor",
    ],
  ],
  [
    "M-7 -7h14v14H-7Z M-4 0h8m-4-4v8",
    [
      "Burrow Maintenance",
      "Efficient Maintenance",
      "Field Maintenance",
      "Fire Extinguisher",
      "Maintenance Array",
    ],
  ],
  [
    "M0 -8l2 6 6 2-6 2-2 6-2-6-6-2 6-2Z M5-8v4m-2-2h4",
    ["Photon Coating", "Photon Emission", "Photon Loop"],
  ],
  [
    "M-7 -3a7 7 0 1 1 0 6 M-8 -8v6h6 M0-3v6m-3-3h6",
    ["Field Reassembly", "Quantum Reassembly", "Wreckage Recycling"],
  ],
  [
    "M-8 -5v10m16-10v10 M-8 0H8m-3-3 3 3-3 3M-5-3l-3 3 3 3",
    ["Extended Range Ammo", "Range Enhancement"],
  ],
  [
    "M-7 6l5-12 2 12 5-12 2 12M-8 0H8",
    [
      "Doubleshot",
      "Dual Wield",
      "Burst Mode",
      "Launcher Overload",
      "Secondary Armament",
      "Counter-Fire",
      "Quick Reload",
    ],
  ],
  [
    "M-8 0h9l3-2 4 2-4 2-3-2 M-7-4h4m-4 8h4",
    [
      "Armor-Piercing Bullets",
      "Culling Rounds",
      "Solid Shot",
      "Suppression Shots",
      "Chamber Compression",
    ],
  ],
  [
    "M0-8l2 5 5-2-2 5 3 3-5 1-3 4-2-5-5 1 2-5-3-4 5 1Z",
    [
      "High-Explosive Ammo",
      "Grenade Launcher",
      "Final Blitz",
      "Wreckage Detonation",
    ],
  ],
  [
    "M2-8l-7 9h5l-2 7 7-10H0Z",
    [
      "Electromagnetic Barrage",
      "Electromagnetic Bomb",
      "Electromagnetic Cloud",
      "Electromagnetic Explosion",
      "Electromagnetic Interference",
      "Electromagnetic Shot",
      "Ionization",
    ],
  ],
  [
    "M-6 3q0-3 4-5 3-2 2-6 6 5 6 11a6 5 0 1 1-12 0Z M-2 5q0-2 2-4 2 2 2 4",
    [
      "Ignite",
      "Incendiary Bomb",
      "Napalm",
      "Scorching Charge",
      "Scorching Fire",
      "Sticky Oil Bomb",
    ],
  ],
  [
    "M0 -8q5 6 5 10a5 5 0 0 1-10 0q0-4 5-10Z M-2 3h4",
    ["Acid Attack", "Acidic Explosion"],
  ],
  [
    "M-8 6 0-6 8 6 M-4 0 0-7 4 0 M0 0v6",
    [
      "Aerial Specialization",
      "Air Defense Mark",
      "Anti-Aerial",
      "Anti-Air Barrage",
      "Anti-Air Missile",
      "Anti-Aircraft Ammunition",
    ],
  ],
  [
    "M-8 6H8 M-6 2h12 M0-8v7m-3-3 3 3 3-3",
    ["Ground Targeting", "Ground Specialization", "Land Cruiser"],
  ],
  [
    "M-6 6q-4-6 0-12m3 10q-2-4 0-8m4 5 7-5-3 7Z M-2 4l3-3",
    ["Missile Interceptor"],
  ],
  [
    "M-7 6l2-6 8-7 4-1-1 4-7 8Z M-8 1h3v-3m4 9V4h3",
    [
      "Gun-launched Missile",
      "Heavy Missile",
      "Homing Missile",
      "Swarm Missiles",
      "Saturation Bombardment",
      "Overlord Artillery",
      "Floating Artillery Array",
    ],
  ],
  [
    "M-8-6h16V7H-8Z M-4-6v-2m8 2v-2 M-4 0h8m-4-4v8",
    [
      "Crawler Production",
      "Fang Production",
      "Mothership",
      "Phoenix Production",
      "Steel Ball Production",
      "Sledgehammer Production",
      "Summon Hounds",
      "Dark Companion",
      "Shooting Squad",
    ],
  ],
  [
    "M-8-5h5v5h-5Z M3 0h5v5H3Z M-3 2v4h4m-2-7h4v-5",
    ["Mechanical Division", "Replicate", "Electromagnetic Twin"],
  ],
  [
    "M-8 6l6-6-6-6m8 12 6-6-6-6",
    ["Jump Drive", "Kinetic Charge", "Mechanical Rage", "Subterranean Blitz"],
  ],
  [
    "M-7-3v-4h4m6 0h4v4m0 6v4H3m-6 0h-4V3 M-3 0h6m-3-3v6",
    ["Elite Marksman", "Fortified Target Lock", "Scanning Radar"],
  ],
  [
    "M-7 5h4v3h-4Z M3-8h4v3H3Z M-5 5v-7h10v-3 M-8-6h4m-2-2v4 M3 4h5",
    [
      "Enhanced Control",
      "Multi Control",
      "Best Partner",
      "Damage Sharing",
      "Grid Integration",
      "Mobile Power Station",
    ],
  ],
  [
    "M-8 0h5m0 0 10-6m-10 6H7m-10 0 10 6",
    [
      "Chain",
      "Convergent Fire",
      "Energy Diffraction",
      "Fork",
      "Vertical Sweep",
    ],
  ],
  [
    "M-8-4h4l3 4-3 4h-4M1-4h6v8H1Z M4-2v4m-2-2h4",
    ["Energy Absorption", "Degeneration Beam"],
  ],
  [
    "M-7 4q3-8 7-4t7-4m-14 3q3-8 7-4t7-4M-7 8q3-8 7-4t7-4",
    ["Smoke Bomb", "Sandstorm", "Stealth Cloak", "Shockwave", "Whirlwind"],
  ],
  [
    "M-6 7 4-3 7-8 2-5-8 5Z M-6-1l7 7",
    ["Assault Mode", "Impact Drill", "Melee Mode", "Rocket Punch", "Strike"],
  ],
  [
    "M-8 6H8 M-5 6V1h10v5 M-3 1l3-6h7 M0-5v-3m-6 7-2-2",
    ["Siege Mode", "Field Entrenchment"],
  ],
  // Airborne conversion.
  ["M0-8 8 4 0 1-8 4Z M-4 8l4-3 4 3", ["Aerial Mode"]],
  // Spacing between squad members.
  ["M-8-3h4v4h-4Z M4-3h4v4H4Z M-2 4h4v4h-4Z", ["Loose Formation"]],
  // Concentrated beam and charged projectile.
  [
    "M-8-5v10m3-8 13 3-13 3 M5-5l2 2m-2 8 2-2",
    ["Charged Shot", "Disintegration"],
  ],
  // Ground mine.
  ["M-8 5H8 M-6 5l2-5h8l2 5 M0-4v-3m-4 4-2-2m10 2 2-2", ["Spider Mine"]],
  ["M-6 8V4h4V0h4v-4h4M2-8h6v6", ["Combat Evolvement", "Machine Learning"]],
] as const;

export const technologyPaths = new Map<string, string>(
  families.flatMap(([path, names]) =>
    names.map((name) => [name.toLowerCase(), path] as const),
  ),
);
