import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import referenceReplay from "../fixtures/replays/reference-2340.grbr?raw";
import { itemPaths, specialistPath, spellPaths } from "./ui/icons/catalogPaths";
import validReplay from "../fixtures/replays/unknown-and-empty.grbr?raw";
import { App } from "./App";
import { useWorkspace } from "./ui/workspace/store";

afterEach(() => {
  cleanup();
  useWorkspace.setState(useWorkspace.getInitialState(), true);
});

function replayFile(name: string, contents = validReplay) {
  const bytes = new TextEncoder().encode(contents);
  const file = new File([contents], name);
  // jsdom implements File but lacks the Blob.arrayBuffer browser API.
  Object.defineProperty(file, "arrayBuffer", {
    value: async () => bytes.buffer,
  });
  return file;
}

describe("replay workspace", () => {
  it.each(["", "game:"])(
    "shows the catalog effect for Field Recovery and non-unit reinforcements (%s)",
    async (prefix) => {
      const extraDrops = ["1305001", "100002", "10002"]
        .map(
          (id) =>
            `<MatchActionData xsi:type="PAD_ChooseReinforceItem"><ID>${id}</ID></MatchActionData>`,
        )
        .join("");
      const replay = referenceReplay
        .replace(
          /<MatchActionData xsi:type="PAD_ReleaseCommanderSkill">[\s\S]*?<\/MatchActionData>/,
          (release) =>
            release.replace(
              "PAD_ReleaseCommanderSkill",
              `${prefix}PAD_ReleaseCommanderSkill`,
            ) + extraDrops,
        )
        .replace(
          'xsi:type="PAD_ActiveBlueprint"',
          `xsi:type="${prefix}PAD_ActiveBlueprint"`,
        );
      render(<App />);
      fireEvent.change(
        screen.getByLabelText("Replay file", { selector: "input" }),
        {
          target: { files: [replayFile("reference.grbr", replay)] },
        },
      );
      await screen.findByRole("link", { name: "Action Log" });
      fireEvent.click(screen.getByRole("link", { name: "Action Log" }));
      const deployed = screen
        .getAllByText("Field Recovery", { exact: true })
        .find((label) =>
          within(label.closest("li")!).queryByText("sell", { exact: true }),
        );
      const path = (label: HTMLElement | undefined) =>
        label?.querySelector("svg path")?.getAttribute("d");
      const blueprint = screen
        .getAllByText("Field Recovery", { exact: true })
        .find((label) =>
          within(label.closest("li")!).queryByText("tower", { exact: true }),
        );
      expect(path(blueprint)).toBe(spellPaths.get("900001"));
      expect(path(deployed)).toBe(spellPaths.get("900001"));
      expect(path(screen.getByText("Charged Ammo", { exact: true }))).toBe(
        itemPaths.get("1305001"),
      );
      expect(path(screen.getByText("Incendiary Bomb", { exact: true }))).toBe(
        spellPaths.get("100002"),
      );
      expect(path(screen.getByText("Supply Specialist", { exact: true }))).toBe(
        specialistPath("Supply Specialist"),
      );
    },
  );

  it("parses a local replay and shares the round across enabled views", async () => {
    render(<App />);
    const chooser = screen.getByLabelText<HTMLInputElement>("Replay file", {
      selector: "input",
    });
    expect(chooser.accept).toBe(".grbr");
    const replay = replayFile("rounds.GRBR");
    fireEvent.change(chooser, { target: { files: [replay] } });
    await screen.findByRole("heading", { name: "Overview" });
    expect(
      within(screen.getByRole("banner")).getByText(/rounds\.GRBR · Patch 959/),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("link", { name: "Action Log" }));
    expect(screen.getByText("PAD_Experimental")).toBeTruthy();
    fireEvent.change(screen.getByRole("combobox", { name: "Round" }), {
      target: { value: "2" },
    });
    fireEvent.click(screen.getByRole("link", { name: "Raw JSON" }));
    expect(
      screen.getByLabelText<HTMLTextAreaElement>("Pull request template").value,
    ).toContain("tech: 9999");
    fireEvent.click(
      screen.getByRole("checkbox", { name: "Show source records" }),
    );
    expect(
      screen.getByLabelText<HTMLTextAreaElement>("Source records JSON").value,
    ).toContain("original test payload");
    fireEvent.click(screen.getByRole("link", { name: "Action Log" }));
    expect(
      screen.getByRole<HTMLSelectElement>("combobox", { name: "Round" }).value,
    ).toBe("2");
  });

  it("keeps the last match after invalid inputs and can open the demo", async () => {
    render(<App />);
    const dropArea = screen.getByRole("heading", { name: /drop a/i });
    const first = replayFile("first.grbr");
    fireEvent.drop(dropArea, { dataTransfer: { files: [first] } });
    await screen.findByRole("heading", { name: "Overview" });
    fireEvent.drop(dropArea, {
      dataTransfer: { files: [new File([], "notes.txt")] },
    });
    expect(screen.getByRole("alert").textContent).toBe(
      "Choose one .grbr replay file.",
    );
    fireEvent.drop(dropArea, { dataTransfer: { files: [first, first] } });
    expect(screen.getByRole("alert").textContent).toBe(
      "Choose one .grbr replay file.",
    );
    fireEvent.drop(dropArea, {
      dataTransfer: { files: [replayFile("malformed.grbr", "<oops>")] },
    });
    await screen.findByText(/Malformed replay XML/);
    expect(useWorkspace.getState().match?.meta.fileName).toBe("first.grbr");

    fireEvent.click(screen.getByRole("button", { name: "Try demo match" }));
    await screen.findByRole("heading", { name: "Tactical Board" });
    fireEvent.click(screen.getByRole("link", { name: "Change replay" }));
    expect(screen.getByText("flank-pressure.grbr loaded.")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("");
    expect(useWorkspace.getState().match?.rounds).toHaveLength(9);
    expect(useWorkspace.getState().selectedRound).toBe(1);
  });

  it("opens a finding on its board round and keeps the views synchronized", async () => {
    const { container } = render(<App />);
    fireEvent.click(screen.getByRole("button", { name: "Try demo match" }));
    await screen.findByRole("heading", { name: "Tactical Board" });
    fireEvent.click(screen.getByRole("link", { name: "Rule Findings" }));
    fireEvent.change(screen.getByRole("combobox", { name: "Round" }), {
      target: { value: "4" },
    });
    fireEvent.click(
      screen.getByRole("button", {
        name: /show on board: energy tower exposed on the world right, round 4, quartz/i,
      }),
    );
    expect(screen.getByRole("heading", { name: "Round 4" })).toBeTruthy();
    expect(container.querySelector(".board-region")).toBeTruthy();
    expect(
      screen
        .getByRole("button", { name: /Overlord #5/ })
        .getAttribute("data-highlighted"),
    ).toBe("true");

    fireEvent.keyDown(document.body, { key: "ArrowRight" });
    expect(container.querySelector(".board-region")).toBeNull();
    fireEvent.click(screen.getByRole("link", { name: "Rule Findings" }));
    expect(
      screen.getByRole<HTMLSelectElement>("combobox", {
        name: "Round",
      }).value,
    ).toBe("5");
  });
});
