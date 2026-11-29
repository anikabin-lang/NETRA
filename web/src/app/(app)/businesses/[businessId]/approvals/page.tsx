import { Suspense } from "react";

import { ApprovalInbox } from "@/components/vendors/approval-inbox";

export default function ApprovalsPage() {
  return (
    <Suspense fallback={<p className="text-muted-foreground text-sm">Loading approvals…</p>}>
      <ApprovalInbox />
    </Suspense>
  );
}
