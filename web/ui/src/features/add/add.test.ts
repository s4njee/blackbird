import { describe, expect, test } from "vitest";
import { linksIn } from "../../lib/dialogs";
import { fileProblem, lineProblem } from "./AddModal";

describe("add torrent input (E19.7, E19.8)", () => {
  test("magnet lines need an info hash; URLs need http(s)", () => {
    expect(lineProblem("magnet:?xt=urn:btih:0123456789ABCDEF0123456789ABCDEF01234567&dn=x")).toBeUndefined();
    expect(lineProblem("magnet:?dn=x&xt=urn:btih:MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U")).toBeUndefined();
    expect(lineProblem("magnet:?dn=only-a-name")).toMatch(/info hash/);
    expect(lineProblem("magnet:?xt=urn:btih:1234")).toMatch(/info hash/);
    expect(lineProblem("https://example.org/debian.torrent")).toBeUndefined();
    expect(lineProblem("https://tracker.example/download.php?id=4")).toBeUndefined();
    expect(lineProblem("ftp://example.org/a.torrent")).toMatch(/not a magnet/);
    expect(lineProblem("hello")).toMatch(/not a magnet/);
  });

  test("files must be .torrent and at most 10 MiB", () => {
    const file = (name: string, size: number) => new File([new Uint8Array(size)], name);
    expect(fileProblem(file("debian.torrent", 300))).toBeUndefined();
    expect(fileProblem(file("notes.txt", 300))).toMatch(/not a .torrent/);
    expect(fileProblem(file("empty.torrent", 0))).toMatch(/empty/);
    expect(fileProblem(file("big.torrent", 10 * 1024 * 1024 + 1))).toMatch(/larger/);
  });

  test("pasted text yields its magnet links and .torrent URLs", () => {
    const text = "see magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567 and\nhttps://x.example/a.torrent, or https://x.example/page";
    expect(linksIn(text)).toEqual(["magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567", "https://x.example/a.torrent"]);
    expect(linksIn("nothing here")).toEqual([]);
  });
});
