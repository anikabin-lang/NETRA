import { connection } from "next/server";

import { Badge } from "@/components/ui/badge";
import { getBackendHealth } from "@/lib/api/health";

/**
 * Live backend readiness, rendered at request time on the server.
 * Wrap in <Suspense> (required with Cache Components for uncached data).
 */
export async function BackendStatus() {
  // Opt into request-time rendering so NETRA_API_URL is read at runtime.
  await connection();
  const health = await getBackendHealth();

  if (health.state === "unreachable") {
    return (
      <div className="space-y-1">
        <Badge variant="destructive">API unreachable</Badge>
        <p className="text-muted-foreground text-sm">{health.message}</p>
      </div>
    );
  }

  return (
    <dl className="grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 text-sm">
      <dt className="text-muted-foreground">API</dt>
      <dd>
        <Badge variant={health.state === "ready" ? "default" : "destructive"}>
          {health.state === "ready" ? "Ready" : "Not ready"}
        </Badge>
      </dd>
      <dt className="text-muted-foreground">Database</dt>
      <dd>
        <Badge variant={health.database === "up" ? "secondary" : "destructive"}>
          {health.database === "up" ? "Connected" : "Unavailable"}
        </Badge>
      </dd>
      <dt className="text-muted-foreground">Backend version</dt>
      <dd className="font-mono">{health.version}</dd>
    </dl>
  );
}
