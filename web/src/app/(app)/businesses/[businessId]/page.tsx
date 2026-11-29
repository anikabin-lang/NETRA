import { Suspense } from "react";

import { WorkspaceDetails } from "@/components/workspace/workspace-details";

export default function BusinessPage() {
  return (
    <Suspense fallback={<p className="text-muted-foreground text-sm">Loading workspace…</p>}>
      <WorkspaceDetails />
    </Suspense>
  );
}
