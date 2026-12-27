- **La Première Brique says sooner when an export fails.** On Docker and Kubernetes, a sync now stops as
  soon as the site reports an error, instead of waiting 90 seconds. A member with nothing to export yet
  can sync. If the site says so to a member who has loans, the sync fails and the loans stay as they
  were.
