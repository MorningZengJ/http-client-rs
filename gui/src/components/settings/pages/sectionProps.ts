import type { Dispatch, SetStateAction } from "react";
import type {
  AppSettings,
  ProxySettings,
  ResponseOutputSettings,
} from "../../../types";
import type { ProbeState } from "../widgets";

/** Everything a category page needs; pages stay pure renders. */
export interface SectionProps {
  draft: AppSettings;
  patch: (next: Partial<AppSettings>) => void;
  patchProxy: (next: Partial<ProxySettings>) => void;
  patchResponseOutput: (next: Partial<ResponseOutputSettings>) => void;
  probe: ProbeState;
  setProbe: Dispatch<SetStateAction<ProbeState>>;
  runProbe: () => Promise<void>;
}
