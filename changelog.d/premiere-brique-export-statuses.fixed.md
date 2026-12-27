- **La Première Brique says sooner when an export fails.** On Docker and Kubernetes, a sync now stops as
  soon as the site reports an error, instead of waiting 90 seconds. An answer that there is nothing to
  export is no longer waited out either: if you already have loans, the sync fails and they stay as they
  were.
