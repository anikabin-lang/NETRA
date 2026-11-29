"use client";

import { useState, type FormEvent } from "react";
import Link from "next/link";
import { useParams } from "next/navigation";
import { ArrowLeft } from "lucide-react";

import { FormAlert } from "@/components/auth/form-field";
import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ApiError } from "@/lib/api/client";
import {
  EVIDENCE_ACCEPT,
  MAX_EVIDENCE_BYTES,
  humanise,
  requestMessageAdvisory,
  submitEvidence,
  type EvidenceAdvisoryResponse,
  type MessageAdvisoryResponse,
  type ModelAdvisory,
} from "@/lib/api/advisory";
import { errorMessage } from "@/lib/api/identity";
import { AssessmentCard, BusinessContextCard, VendorPicker } from "@/components/vendors/business-context";

const pct = (p: number) => `${(p * 100).toFixed(1)}%`;

export function MessageCheck() {
  const [mode, setMode] = useState<"message" | "evidence">("message");
  const { businessId } = useParams<{ businessId: string }>();
  return (
    <div className="mx-auto grid max-w-5xl gap-6">
      <Link href={`/businesses/${businessId}`} className="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm">
        <ArrowLeft className="size-4" aria-hidden /> Back to workspace
      </Link>
      <div className="flex flex-wrap gap-2" role="tablist" aria-label="What to check">
        <Button type="button" variant={mode === "message" ? "default" : "outline"} onClick={() => setMode("message")} role="tab" aria-selected={mode === "message"}>
          Paste a message
        </Button>
        <Button type="button" variant={mode === "evidence" ? "default" : "outline"} onClick={() => setMode("evidence")} role="tab" aria-selected={mode === "evidence"}>
          Upload evidence (PDF, image, EML)
        </Button>
      </div>
      {mode === "message" ? <PasteMessage businessId={businessId} /> : <UploadEvidence businessId={businessId} />}
    </div>
  );
}

function PasteMessage({ businessId }: { businessId: string }) {
  const { session } = useSession();
  const [form, setForm] = useState({ from_name: "", from_address: "", reply_to: "", subject: "", body: "" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<MessageAdvisoryResponse | null>(null);
  const [vendorId, setVendorId] = useState("");

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(await requestMessageAdvisory(session.csrf_token, businessId, { ...form, vendor_id: vendorId || undefined }));
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 503
          ? "The NETRA-BEC model service is not available. No prediction was made."
          : errorMessage(err),
      );
    } finally {
      setBusy(false);
    }
  }

  const field = (key: keyof typeof form, label: string, placeholder = "") => (
    <div className="grid gap-1.5">
      <Label htmlFor={key}>{label}</Label>
      <Input id={key} value={form[key]} placeholder={placeholder} onChange={(e) => setForm({ ...form, [key]: e.target.value })} />
    </div>
  );

  return (
    <div className="grid gap-6">
      <Card>
        <CardHeader>
          <CardTitle as="h1">Message check</CardTitle>
          <CardDescription>
            Paste a supplier or payment message. NETRA&apos;s own model (NETRA-BEC) returns <strong>advisory</strong> signals. It does not
            approve, block or verify anything, and its scores are not fraud probabilities.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="grid gap-4">
            <div className="grid gap-4 sm:grid-cols-2">
              {field("from_name", "Sender name (optional)")}
              {field("from_address", "Sender address (optional)", "accounts@vendor.example")}
              {field("reply_to", "Reply-To (optional)")}
              {field("subject", "Subject (optional)")}
            </div>
            <VendorPicker businessId={businessId} value={vendorId} onChange={setVendorId} />
            <div className="grid gap-1.5">
              <Label htmlFor="body">Message</Label>
              <textarea
                id="body"
                required
                rows={8}
                maxLength={20000}
                value={form.body}
                onChange={(e) => setForm({ ...form, body: e.target.value })}
                className="border-input bg-background rounded-md border px-3 py-2 text-sm"
              />
            </div>
            <FormAlert message={error} />
            <Button type="submit" disabled={busy || !form.body.trim()}>
              {busy ? "Running the model…" : "Check message"}
            </Button>
          </form>
        </CardContent>
      </Card>
      <p role="status" className="sr-only">
        {busy ? "Checking the message…" : result ? "Check complete. The result is shown below." : ""}
      </p>
      {result && <Result r={result} businessId={businessId} />}
    </div>
  );
}

function Result({ r, businessId }: { r: MessageAdvisoryResponse; businessId: string }) {
  return (
    <div className="grid gap-4" data-testid="advisory-result">
      <BusinessContextCard ctx={r.business_context} businessId={businessId} />
      <ModelSignals a={r.model_advisory} />
      <AssessmentCard r={r.risk_assessment} />
    </div>
  );
}

function ModelSignals({ a }: { a: ModelAdvisory }) {
  const present = a.indicators.filter((i) => i.present);
  return (
      <Card>
        <CardHeader>
          <CardTitle as="h2" className="flex flex-wrap items-center gap-2">
            Model prediction <Badge variant="secondary">advisory</Badge>
          </CardTitle>
          <CardDescription>
            {a.model.id} {a.model.version} · registry status: {a.model.registry_status} (not adopted) · {a.worker_timing_ms} ms
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4 text-sm">
          <section>
            <h3 className="font-medium">Communication intent</h3>
            <p>
              {humanise(a.intent.label)} <span className="text-muted-foreground">(model confidence {pct(a.intent.probability)})</span>
              {a.intent.low_confidence && <Badge variant="outline" className="ml-2">uncertain</Badge>}
            </p>
            {a.intent.alternatives.length > 0 && (
              <p className="text-muted-foreground">
                Alternatives: {a.intent.alternatives.map((x) => `${humanise(x.label)} ${pct(x.probability)}`).join(" · ")}
              </p>
            )}
          </section>
          <section>
            <h3 className="font-medium">Manipulation indicators detected by the model</h3>
            {present.length === 0 ? (
              <p className="text-muted-foreground">None above threshold. This does not mean the message is safe.</p>
            ) : (
              <ul className="list-disc pl-5">
                {present.map((i) => (
                  <li key={i.label}>
                    {humanise(i.label)} <span className="text-muted-foreground">({pct(i.probability)}, threshold {pct(i.threshold)})</span>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section>
            <h3 className="font-medium">Generic phishing/spam signal</h3>
            <p>
              {a.phishing.label === "phishing" ? "Resembles phishing/spam" : "Does not resemble phishing/spam"}{" "}
              <span className="text-muted-foreground">
                (score {a.phishing.score.toFixed(3)} vs threshold {a.phishing.threshold.toFixed(3)}; not a calibrated probability)
              </span>
              {a.phishing.near_threshold && <Badge variant="outline" className="ml-2">near threshold</Badge>}
            </p>
          </section>
          {a.explanation && a.explanation.sentences.length > 0 && (
            <section>
              <h3 className="font-medium">Sentences that most changed the model output</h3>
              <ul className="list-disc pl-5">
                {a.explanation.sentences.map((s) => (
                  <li key={s.sentence_index}>
                    “{s.excerpt}” <span className="text-muted-foreground">(phishing Δ {s.phishing_delta.toFixed(3)}, intent Δ {s.intent_delta.toFixed(3)})</span>
                  </li>
                ))}
              </ul>
            </section>
          )}
          <section>
            <h3 className="font-medium">Model limitations</h3>
            <ul className="text-muted-foreground list-disc pl-5">
              {a.limitations.map((l) => (
                <li key={l}>{l}</li>
              ))}
            </ul>
          </section>
        </CardContent>
      </Card>
  );
}

function UploadEvidence({ businessId }: { businessId: string }) {
  const { session } = useSession();
  const [file, setFile] = useState<File | null>(null);
  const [hindi, setHindi] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<EvidenceAdvisoryResponse | null>(null);
  const [vendorId, setVendorId] = useState("");

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!file) return;
    if (file.size > MAX_EVIDENCE_BYTES) {
      setError("The file is larger than 15 MB.");
      return;
    }
    setBusy(true);
    setError(null);
    setResult(null);
    try {
      setResult(await submitEvidence(session.csrf_token, businessId, file, hindi ? "en,hi" : "en", {}, vendorId || undefined));
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 503
          ? "The document or model service is not available. Nothing was processed."
          : errorMessage(err),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid gap-6">
      <Card>
        <CardHeader>
          <CardTitle as="h1">Evidence check</CardTitle>
          <CardDescription>
            Upload a PDF invoice, a scanned page, a screenshot, an image or an .eml file (max 15 MB). NETRA extracts text locally (native
            PDF text first, OCR only for scanned pages), reads QR codes without opening them, proposes financial field candidates and runs
            NETRA-BEC on the text. Nothing extracted is a verified fact.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} className="grid gap-4">
            <input
              type="file"
              accept={EVIDENCE_ACCEPT}
              aria-label="Evidence file"
              onChange={(e) => setFile(e.target.files?.[0] ?? null)}
              className="text-sm"
            />
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={hindi} onChange={(e) => setHindi(e.target.checked)} /> Also recognise Hindi (Devanagari)
            </label>
            <VendorPicker businessId={businessId} value={vendorId} onChange={setVendorId} />
            <FormAlert message={error} />
            <Button type="submit" disabled={busy || !file}>
              {busy ? "Processing locally…" : "Process evidence"}
            </Button>
          </form>
        </CardContent>
      </Card>
      <p role="status" className="sr-only">
        {busy ? "Processing the evidence…" : result ? "Processing complete. The result is shown below." : ""}
      </p>
      {result && <EvidenceResult r={result} businessId={businessId} />}
    </div>
  );
}

function EvidenceResult({ r, businessId }: { r: EvidenceAdvisoryResponse; businessId: string }) {
  const d = r.document;
  const qr = d.pages.flatMap((p) => p.qr_codes.map((q) => ({ ...q, page: p.page })));
  return (
    <div className="grid gap-4" data-testid="evidence-result">
      <Card>
        <CardHeader>
          <CardTitle as="h2">1. Original evidence</CardTitle>
        </CardHeader>
        <CardContent className="grid gap-1 text-sm">
          <p>
            {r.evidence.filename ?? "(no name)"} · {r.evidence.detected_type.toUpperCase()} · {(r.evidence.bytes / 1024).toFixed(1)} KB
          </p>
          <p className="text-muted-foreground break-all">SHA-256 {r.evidence.sha256}</p>
          <p>
            Processing status: <Badge variant={d.status === "processed" ? "secondary" : "outline"}>{d.status.replaceAll("_", " ")}</Badge>{" "}
            <span className="text-muted-foreground">({d.processing_ms} ms)</span>
          </p>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle as="h2">2. Extracted text and 3. document parsing</CardTitle>
          <CardDescription>
            {d.ocr_engine ? `OCR engine: ${String(d.ocr_engine.engine)} ${String(d.ocr_engine.version)}` : "No OCR needed (native text)"}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-3 text-sm">
          {d.pages.map((p) => (
            <section key={p.page}>
              <h3 className="font-medium">
                Page {p.page} · {p.source.replaceAll("_", " ")}
                {p.mean_confidence !== null && <span className="text-muted-foreground"> · mean OCR confidence {pct(p.mean_confidence)}</span>}
              </h3>
              <pre className="bg-muted max-h-64 overflow-auto rounded p-2 text-xs whitespace-pre-wrap">{p.lines.map((l) => l.text).join("\n")}</pre>
            </section>
          ))}
          {d.tables.length > 0 && (
            <section>
              <h3 className="font-medium">Table rows (kept in order)</h3>
              {d.tables.map((t, i) => (
                <table key={i} className="mt-1 w-full border text-xs">
                  <tbody>
                    {t.rows.map((row, j) => (
                      <tr key={j}>
                        {row.cells.map((c, k) => (
                          <td key={k} className="border px-1">
                            {c}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              ))}
            </section>
          )}
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle as="h2">4. Financial field candidates</CardTitle>
          <CardDescription>Read from the document. Unverified. Account numbers are masked and always need human confirmation.</CardDescription>
        </CardHeader>
        <CardContent className="text-sm">
          {d.field_candidates.length === 0 ? (
            <p className="text-muted-foreground">No candidates found.</p>
          ) : (
            <table className="w-full text-xs">
              <thead>
                <tr className="text-left">
                  <th>Field</th>
                  <th>Value</th>
                  <th>Page</th>
                  <th>Source</th>
                  <th>Status</th>
                </tr>
              </thead>
              <tbody>
                {d.field_candidates.map((c, i) => (
                  <tr key={i} className="border-t">
                    <td>{humanise(c.field)}</td>
                    <td className="break-all">{String(c.normalized ?? c.raw)}</td>
                    <td>{c.page}</td>
                    <td>
                      {c.source}
                      {c.confidence !== null ? ` (${pct(c.confidence)})` : ""}
                    </td>
                    <td>
                      <Badge variant="outline">{c.verification_status === "requires_human_confirmation" ? "confirm manually" : "unverified"}</Badge>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
          {(qr.length > 0 || d.urls.length > 0) && (
            <div className="mt-3 grid gap-1">
              <h3 className="font-medium">QR codes and links (never opened by NETRA)</h3>
              {qr.map((q, i) => (
                <p key={i} className="break-all">
                  Page {q.page} QR ({q.kind.replaceAll("_", " ")}): {q.payload}
                </p>
              ))}
              {d.urls.map((u) => (
                <p key={u.url} className="break-all">
                  Link: {u.url}
                </p>
              ))}
            </div>
          )}
        </CardContent>
      </Card>
      {r.model_advisory.status === "ok" ? (
        <ModelSignals a={r.model_advisory.advisory} />
      ) : (
        <Card>
          <CardHeader>
            <CardTitle as="h2">5. ML signals</CardTitle>
          </CardHeader>
          <CardContent className="text-muted-foreground text-sm">No model prediction: {r.model_advisory.reason}.</CardContent>
        </Card>
      )}
      <BusinessContextCard ctx={r.business_context} businessId={businessId} />
      <AssessmentCard r={r.risk_assessment} />
    </div>
  );
}
