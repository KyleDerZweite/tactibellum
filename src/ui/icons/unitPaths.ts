// Original schematics drawn in board coordinates, centered on the unit.
export const unitPaths = new Map<string, string>([
  // Fortress: broad shoulders, launch racks and a reinforced chest.
  [
    "1",
    "M-3 -6V-8H3V-6H8V2H5V8H1V4H-1V8H-5V2H-8V-6Z M-6 -3h2m8 0h2 M-2 -3h4v4h-4Z",
  ],
  // Marksman: long rifle along the side of a narrow walker.
  ["2", "M-4 -5h6l1 7-2 2v4h-2V4h-2v4h-2V2Z M-2 -2h2 M5 4V-9h2V1Z M3 0h2"],
  // Vulcan: paired burners and a central fuel reservoir.
  [
    "3",
    "M-4 -5h8l2 6-2 5h-8l-2-5Z M-8 1v-8h3v6m13 2v-8H5v6 M-3 6v2m6-2v2 M0 -2q5 5 0 6-5-1 0-6Z",
  ],
  // Melting Point: emitter between two heavy support feet.
  [
    "4",
    "M-3 -3v-3h6v3l3 3v4H-6V0Z M-6 2l-3 5h5l1-3m9-2 3 5H4L3 4 M0 -7v-2m-2 1-2-1m6 1 2-1 M-2 1h4",
  ],
  // Rhino: prominent horn and forward fists.
  [
    "5",
    "M-4 -3l4-6 1 5 3 1 1 7H-5Z M-5 -1h-4v5h4m10-5h4v5H5 M-4 4l-2 4h4m6-4 2 4H2 M-2 0h4",
  ],
  // Wasp: compact body with paired swept wings.
  ["6", "M0 -7l2 4 7-2-2 5-4 2 2 4-3-1-2 4-2-4-3 1 2-4-4-2-2-5 7 2Z M-2 2h4"],
  // Mustang: low wheeled chassis and offset gun.
  [
    "7",
    "M-7 0l3-4h7l2 4h3v4H-8V0Z M-1 -4v-3h8 M-5 4a2 2 0 1 0 4 0m3 0a2 2 0 1 0 4 0",
  ],
  // Steel Ball: spherical shell with a segmented belt.
  [
    "8",
    "M8 0a8 8 0 1 0-16 0 8 8 0 1 0 16 0Z M-7 -3h14 M-7 3h14 M-3 -3v6m6-6v6",
  ],
  // Fang: light infantry with a shoulder-mounted barrel.
  ["9", "M-4 -4v-3h4v3Z M-6 -2h7l1 5h-7Z M-4 3l-2 5m6-5 2 5 M1 0h7v-4H3v2"],
  // Crawler: low articulated body with splayed legs.
  [
    "10",
    "M-5 2l2-4h5l4 3-2 3h-7Z M-4 2l-4 2-1 3m7-4-2 5m5-4 3 4m0-5 4 3 M-1 -2l-1-3m5 4 2-4",
  ],
  // Overlord: wide carrier hull with lateral thrusters.
  [
    "11",
    "M0 -9l4 3 1 4 4 3v5H5L3 8h-6l-2-2h-4V1l4-3 1-4Z M-3 0h6v4h-6Z M-6 2v2m12-2v2",
  ],
  // Stormcaller: elevated bank of launch tubes.
  [
    "12",
    "M-8 3H7l2 2v3H-9V5Z M-6 3l4-4m-4 0 8-8 5 5-8 7Z M-4 1l8-8m-5 8 6-6 M-6 6H6",
  ],
  // Sledgehammer: squared tracks and forward-facing turret.
  [
    "13",
    "M-8 -5h4V8h-4Z M4 -5h4V8H4Z M-4 -2h2v-2h1v-5h2v5h1v2h2 M-2 -2v5h4v-5 M-4 6h8",
  ],
  // Hacker: relay dish on a tripod.
  [
    "14",
    "M-7 -6q2 10 12 8l-6-7-6-1Z M-2 -2l4-4m1-1 2-2 M0 2v3l-5 3m5-3 5 3 M0 5v4",
  ],
  // Arclight: central pulse aperture on a wide stance.
  ["15", "M-6 -2l3-4h6l3 4-2 5h-8Z M-4 3l-4 5h5l3-5 3 5h5L4 3 M0 -3l-2 3h4Z"],
  // Phoenix: split tail and twin forward spars.
  ["16", "M0 -8l2 5 6-3v5l-4 3v5L0 4l-4 3V2l-4-3v-5l6 3Z M0 -3v4"],
  // War Factory: tracked assembly bay.
  [
    "17",
    "M-9 -6h3V8h-3Z M6 -6h3V8H6Z M-6 -5h3v-3h6v3h3 M-6 6h2v-7h8v7h2 M-2 2h4v4h-4Z",
  ],
  // Wraith: rotor pods around a central hull.
  [
    "18",
    "M-3 -5h6l2 5-2 6h-6l-2-6Z M-5 0h-2m12 0h2 M-7 -6a2 3 0 1 0 0 6 2 3 0 1 0 0-6Z M7 -6a2 3 0 1 0 0 6 2 3 0 1 0 0-6Z M-2 1h4",
  ],
  // Scorpion: claws and a raised stinger.
  [
    "19",
    "M-4 0h8v5l-4 3-4-3Z M-4 2l-4-2v-5l3 2m9 5 4-2v-5L5-3 M0 0v-5l3-2-2-2 M-2 4h4",
  ],
  // Fire Badger: flame nozzle ahead of a low tank hull.
  [
    "20",
    "M-8 1h16v6H-8Z M-6 4h12 M-5 1v-3h10v3 M0 -3q-5-1-1-6 0 3 3 3 2 3-2 3Z",
  ],
  // Sabertooth: two long barrels ahead of a wedge hull.
  ["21", "M-8 0l3-4h10l3 4-2 8H-6Z M-5 3l3-1V-9h-3Z M5 3 2 2V-9h3Z M-4 6h8"],
  // Typhoon: large drum pods around a central breech.
  [
    "22",
    "M-3 -5h6v11h-6Z M-8 -3h5v8h-5Z M3 -3h5v8H3Z M-7 -3v-5m2 5v-5m10 5v-5m2 5v-5 M-5 5v3m10-3v3 M-1 -1h2",
  ],
  // Sandworm: open circular maw with a curved segmented tail.
  [
    "23",
    "M-3 -7q6-4 9 1t-1 8q-2 2-6 1-4 1-2 5-7-1-5-5 1-3 4-4-2-3 1-6Z M-2 -5l3 4 3-4 M-7 2l4 2",
  ],
  // Tarantula: compact body and eight radiating legs.
  [
    "24",
    "M-3 -3l3-3 3 3v6l-3 3-3-3Z M-3 -2l-4-2-2-3m6 7-5-1-1 2m6 0-5 2-1 3m6-3-3 3v2 M3 -2l4-2 2-3m-6 7 5-1 1 2m-6 0 5 2 1 3m-6-3 3 3v2",
  ],
  // Phantom Ray: broad tapered wing and a single trailing spine.
  ["25", "M0 -7 9 1 8 4 3 2 0 8-3 2-8 4-9 1Z M-3 -1 0-4 3-1 0 2Z"],
  // Farseer: long hull and transverse sensor boom.
  [
    "26",
    "M0 -9l3 5v10L0 8l-3-2V-4Z M-3 -2h-5v5h5m6-5h5v5H3 M0 -2v5 M-7 5v2m14-2v2",
  ],
  // Raiden: overhead conductors on a split armored hull.
  [
    "27",
    "M-7 -5h4l1 3h4l1-3h4l2 7-3 5H2L0 5l-2 2h-4l-3-5Z M1 -9l-3 5h3L0 0 M-6 1v3m12-3v3",
  ],
  // Hound: angular head and four running legs.
  [
    "28",
    "M-8 -5l3 1 2-3 2 4h6l3 4-3 2h-9l-2-4-2-1Z M-4 3l-2 5m4-5 1 4m5-4-1 4m3-5 2 5",
  ],
  // Abyss: heavy airborne hull with a central emitter slot.
  [
    "29",
    "M0 -9l4 3 1 3 4 2v7L4 8 0 6l-4 2-5-2v-7l4-2 1-3Z M0 -5l2 4-2 5-2-5Z M-6 1v4m12-4v4",
  ],
  // Void Eye: lens suspended inside an open frame.
  [
    "30",
    "M-9 0q9-13 18 0-9 13-18 0Z M3 0a3 3 0 1 0-6 0 3 3 0 1 0 6 0Z M-5-6l-2-2m12 2 2-2 M-5 6l-2 2m12-2 2 2",
  ],
  // Vortex: three curved vanes around a central reactor.
  [
    "31",
    "M2 0a2 2 0 1 0-4 0 2 2 0 0 0 4 0Z M0-4C0-8 5-10 8-6C5-7 3-5 3-3 M4 1C8 3 8 8 3 9C5 6 3 4 1 4 M-4 2C-8 4-10 0-8-5C-8-2-6 0-4-1",
  ],
  // Centurion: tall armored body with two side blades.
  [
    "32",
    "M-2 -8h4v4l3 2-2 6H-3l-2-6 3-2Z M-3 4l-2 4m8-4 2 4 M-5 0l-4-4 1 9 2 1m11-6 4-4-1 9-2 1 M-2 -1h4",
  ],
  // Mountain: terraced armor and two lateral batteries.
  [
    "2002",
    "M-9 8h18V3H6v-5H3v-4H1v-3h-2v3h-2v4h-3v5h-3Z M-6 3h3v2h-3m12-2H3v2h3 M-2 0h4",
  ],
  // Death Knell: flared bell around a vertical beam emitter.
  [
    "death-knell",
    "M0 -9l3 3v3l2 5 4 3v2H-9V5l4-3 2-5v-3Z M0 -4v8 M-3 7l-2 2m8-2 2 2",
  ],
]);

export const unknownPath = "M-4 -4a4 4 0 0 1 8 0c0 3-4 3-4 6v1 M0 6v1";
