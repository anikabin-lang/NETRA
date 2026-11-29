import { Suspense } from "react";

import { VendorDirectory } from "@/components/vendors/vendor-directory";

export default function VendorsPage() {
  return (
    <Suspense fallback={<p className="text-muted-foreground text-sm">Loading vendors…</p>}>
      <VendorDirectory />
    </Suspense>
  );
}
