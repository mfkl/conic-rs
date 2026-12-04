pluginManagement {
    repositories {
        google()
        mavenCentral()
        gradlePluginPortal()
    }
}
dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "conic"
include(":app")
// The core .aar. By default it is built from source, which needs the Rust
// toolchain (see core/ffi/android). -Pconic.coreAar=<path> takes a prebuilt
// one instead, such as CI's conic-core-aar artifact, and needs no Rust.
if (providers.gradleProperty("conic.coreAar").orNull == null) {
    include(":core")
    project(":core").projectDir = file("../../core/ffi/android")
}
