plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "org.videolan.conic"
    compileSdk = 36
    defaultConfig {
        applicationId = "org.videolan.conic"
        minSdk = 23
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        // Only the ABIs the core is built for (JNA ships more).
        ndk { abiFilters += (findProperty("conic.abis") as String).split(",").map { it.trim() } }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
}

dependencies {
    val coreAar = findProperty("conic.coreAar") as String?
    if (coreAar == null) {
        implementation(project(":core"))
    } else {
        // A file dependency carries no POM: add the core's own dependencies
        // (core/ffi/android/build.gradle.kts) by hand.
        implementation(files(rootDir.resolve(coreAar)))
        implementation("net.java.dev.jna:jna:5.19.1@aar")
    }
    implementation(platform("androidx.compose:compose-bom:2026.03.01"))
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.12.4")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.10.0")
}
