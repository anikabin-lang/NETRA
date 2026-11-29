// Typed Laya questions, shared by the Node evaluator, truncation check and the
// Python reference evaluator (all read questions.json, so they cannot drift).
import { readFileSync } from "node:fs";
export const QUESTIONS = JSON.parse(readFileSync(new URL("./questions.json", import.meta.url), "utf8"));
