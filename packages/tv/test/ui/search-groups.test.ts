import { describe, expect, it } from "vitest";
import { libraryGroups } from "../../src/ui/screens/search-groups";
import fixture from "../fixtures/search-groups.json";

/** Search's library rows in the order the server first lists each kind, pinned for both Samsung apps by search-groups.json. */
describe("search's library rows", () => {
  for (const c of fixture.cases) {
    it(c.name, () => {
      expect(libraryGroups(c.items)).toEqual(c.groups);
    });
  }
});
