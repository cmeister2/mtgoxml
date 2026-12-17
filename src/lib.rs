#![doc = include_str!("../docs/usage.md")]

mod artwork;
mod dataxml;
mod error;
mod resource;

pub mod avatar;
pub mod carddata;
pub mod cardstyle;
pub mod imagenames;

#[cfg(feature = "http")]
mod client;

/// ClickOnce parsing and manifest metadata used by this crate.
pub use clickonce;
/// URL type used for manifest and payload locations.
pub use url::Url;

pub use artwork::{ArtworkError, ArtworkResolver};
pub use carddata::{CardDatabase, CardView, FriendlyObject, ResolvedObject};
#[cfg(feature = "http")]
pub use client::{Client, transport};
pub use error::Error;
pub use resource::{Resource, ResourceKind};

use clickonce::{AssemblyDependency, AssemblyVersion, Manifest, resolve};

/// The official live MTGO ClickOnce deployment endpoint.
pub const LIVE_DEPLOYMENT_URL: &str =
    "http://mtgo.patch.daybreakgames.com/patch/mtg/live/client/MTGO.application";

/// A deployment and its discovered application-manifest location.
#[derive(Debug, Clone)]
pub struct Deployment(resolve::Deployment);

impl Deployment {
    /// Parse a deployment from bytes fetched from the given URL.
    ///
    /// Use the final response URL when the request followed redirects.
    ///
    /// # Errors
    /// Returns URL or parsing errors, a wrong manifest kind, or an error if there
    /// is not exactly one downloadable application-manifest reference.
    pub fn from_bytes(url: &str, bytes: &[u8]) -> Result<Self, Error> {
        Ok(Self(resolve::Deployment::from_bytes(url, bytes)?))
    }

    /// Resolve an already parsed deployment's application-manifest reference.
    ///
    /// # Errors
    /// Returns errors for unsupported URLs, a wrong manifest kind, invalid
    /// codebases, or a missing or ambiguous application-manifest reference.
    pub fn from_manifest(url: Url, manifest: Manifest) -> Result<Self, Error> {
        Ok(Self(resolve::Deployment::from_manifest(url, manifest)?))
    }

    /// The deployment's source URL.
    pub fn url(&self) -> &Url {
        self.0.url()
    }

    /// The complete deployment metadata, including declared signatures and hashes.
    pub fn manifest(&self) -> &Manifest {
        self.0.manifest()
    }

    /// The application manifest to fetch next.
    pub fn application_manifest_url(&self) -> &Url {
        self.0.application_manifest_url()
    }

    /// The unique application reference selected from the deployment manifest.
    ///
    /// This retains its declared identity, codebase, byte size, and hashes for
    /// callers that capture or verify the application-manifest response.
    pub fn application_reference(&self) -> &AssemblyDependency {
        self.0.application_reference()
    }

    /// Whether payload URLs must end in `.deploy`; omission defaults to false.
    pub fn map_file_extensions(&self) -> bool {
        self.0.map_file_extensions()
    }

    /// Parse the referenced application manifest and discover its resources.
    ///
    /// This assumes the application manifest was fetched from
    /// [`Self::application_manifest_url`] without a redirect. For a redirected
    /// response, use [`Self::with_application`] with the final URL instead.
    ///
    /// # Errors
    /// Returns parsing errors or the errors described by [`Self::with_application`].
    pub fn with_application_bytes(self, bytes: &[u8]) -> Result<Application, Error> {
        Ok(self.0.with_application_bytes(bytes)?.into())
    }

    /// Build a resource catalog using the application manifest's final source URL.
    ///
    /// # Errors
    /// Returns errors for unsupported URLs, a wrong manifest kind, an identity
    /// that differs from the deployment reference, invalid resource locations,
    /// or duplicate resource paths.
    pub fn with_application(self, url: Url, manifest: Manifest) -> Result<Application, Error> {
        Ok(self.0.with_application(url, manifest)?.into())
    }
}

/// A versioned MTGO application and all of its declared downloadable resources.
#[derive(Debug, Clone)]
pub struct Application {
    /// The deployment that selected this application version.
    deployment: Deployment,
    /// The application manifest's final source URL.
    url: Url,
    /// The complete parsed application metadata.
    manifest: Manifest,
    /// Nonassembly files followed by downloadable assemblies, in their original order.
    resources: Vec<Resource>,
}

impl Application {
    /// Create an empty card database bound to this application snapshot.
    ///
    /// Insert parsed components with [`CardDatabase::insert`], or enable `http`
    /// and use `Client::load_card_sets` or `Client::load_card_database`.
    pub fn card_database(&self) -> CardDatabase {
        CardDatabase::new(self)
    }

    /// The deployment that selected this application.
    pub fn deployment(&self) -> &Deployment {
        &self.deployment
    }

    /// The source URL used to resolve payload locations.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// The complete application metadata.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The application's declared four-part assembly version.
    pub fn version(&self) -> Option<AssemblyVersion> {
        self.manifest.identity.version
    }

    /// All files and downloadable assemblies, including optional resources.
    pub fn resources(&self) -> &[Resource] {
        &self.resources
    }

    /// Find a declared resource, ignoring ASCII case and directory separators.
    ///
    /// Lookup uses the logical path rather than the download URL or its `.deploy`
    /// suffix. URL-escaped codebases retain their declared spelling.
    pub fn resource(&self, path: &str) -> Option<&Resource> {
        let path = path.replace('\\', "/");
        self.resources
            .iter()
            .find(|resource| resource.path.eq_ignore_ascii_case(&path))
    }

    /// Enumerate resources whose declared filenames end in `.xml`.
    pub fn xml_resources(&self) -> impl Iterator<Item = &Resource> {
        self.resources.iter().filter(|resource| resource.is_xml())
    }

    /// Enumerate resources declared inside MTGO's `CardDataSource` directory.
    pub fn card_data_resources(&self) -> impl Iterator<Item = &Resource> {
        self.resources
            .iter()
            .filter(|resource| resource.is_card_data())
    }
}

impl From<resolve::Application> for Application {
    fn from(application: resolve::Application) -> Self {
        let (deployment, url, manifest, resources) = application.into_parts();
        Self {
            deployment: Deployment(deployment),
            url,
            manifest,
            resources: resources.into_iter().map(Resource::from).collect(),
        }
    }
}
