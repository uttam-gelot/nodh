/**
 * The S3-compatible providers the Add Location form knows. The same list is in the README
 * and on the website: keep the three in step.
 */
export type S3Provider = {
  id: string;
  label: string;
  /** Set when every bucket of the provider has the same endpoint. */
  endpoint?: string;
  /** Set when every bucket of the provider has the same region. */
  region?: string;
  endpointPlaceholder: string;
  regionPlaceholder: string;
  /** Where the endpoint is found, or what the provider calls things. */
  hint?: string;
};

export const AMAZON_S3 = "aws";
export const OTHER_S3 = "other";

export const s3Providers: S3Provider[] = [
  {
    id: AMAZON_S3,
    label: "Amazon S3",
    endpointPlaceholder: "",
    regionPlaceholder: "us-east-1",
  },
  {
    id: "b2",
    label: "Backblaze B2",
    endpointPlaceholder: "https://s3.us-west-004.backblazeb2.com",
    regionPlaceholder: "us-west-004",
    hint: "The region is the middle part of the endpoint. Use an application key, not the master key.",
  },
  {
    id: "r2",
    label: "Cloudflare R2",
    region: "auto",
    endpointPlaceholder: "https://<account ID>.r2.cloudflarestorage.com",
    regionPlaceholder: "auto",
    hint: "Create an R2 API token with Object Read & Write. Its page shows the endpoint and both keys.",
  },
  {
    id: "spaces",
    label: "DigitalOcean Spaces",
    endpointPlaceholder: "https://nyc3.digitaloceanspaces.com",
    regionPlaceholder: "nyc3",
    hint: "Leave the name of the Space out of the endpoint.",
  },
  {
    id: "gcs",
    label: "Google Cloud Storage",
    endpoint: "https://storage.googleapis.com",
    region: "auto",
    endpointPlaceholder: "https://storage.googleapis.com",
    regionPlaceholder: "auto",
    hint: "Create an HMAC key under Settings › Interoperability.",
  },
  {
    id: "hetzner",
    label: "Hetzner Object Storage",
    endpointPlaceholder: "https://fsn1.your-objectstorage.com",
    regionPlaceholder: "fsn1",
  },
  {
    id: "ovh",
    label: "OVHcloud",
    endpointPlaceholder: "https://s3.gra.io.cloud.ovh.net",
    regionPlaceholder: "gra",
    hint: "Write the region in lower case.",
  },
  {
    id: "scaleway",
    label: "Scaleway",
    endpointPlaceholder: "https://s3.fr-par.scw.cloud",
    regionPlaceholder: "fr-par",
  },
  {
    id: "storj",
    label: "Storj",
    endpoint: "https://gateway.storjshare.io",
    endpointPlaceholder: "https://gateway.storjshare.io",
    regionPlaceholder: "Leave empty",
  },
  {
    id: "wasabi",
    label: "Wasabi",
    endpointPlaceholder: "https://s3.eu-central-1.wasabisys.com",
    regionPlaceholder: "eu-central-1",
  },
  {
    id: OTHER_S3,
    label: "Other or self-hosted",
    endpointPlaceholder: "https://s3.example.com",
    regionPlaceholder: "us-east-1",
    hint: "For Garage, MinIO, SeaweedFS or Ceph. Most of them need path-style addressing.",
  },
];

export function s3Provider(id: string): S3Provider {
  const provider = s3Providers.find((candidate) => candidate.id === id);
  if (!provider) throw new Error(`Unknown S3 provider: ${id}`);
  return provider;
}
