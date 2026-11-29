import { Suspense } from "react";

import { BackendStatus } from "@/components/backend-status";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { CreateWorkspaceForm, JoinWorkspaceForm, WorkspaceList } from "@/components/workspace/workspace-list";

export default function DashboardPage() {
  return (
    <div className="mx-auto max-w-5xl space-y-6">
      <div className="space-y-1">
        <h1 className="font-heading text-2xl font-semibold tracking-tight">Workspaces</h1>
        <p className="text-muted-foreground text-sm">
          Understand the communication. Verify it against business context. Identify the risk. Respond before money
          is lost.
        </p>
      </div>

      <WorkspaceList />

      <div className="grid gap-6 md:grid-cols-2">
        <CreateWorkspaceForm />
        <JoinWorkspaceForm />
      </div>

      <Card>
        <CardHeader>
          <CardTitle>System status</CardTitle>
          <CardDescription>Live readiness of the NETRA backend</CardDescription>
        </CardHeader>
        <CardContent>
          <Suspense fallback={<p className="text-muted-foreground text-sm">Checking backend…</p>}>
            <BackendStatus />
          </Suspense>
        </CardContent>
      </Card>
    </div>
  );
}
