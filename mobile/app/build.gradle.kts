plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

// Google only lets apps sign in that it knows by name and signing key. Set this to the key that is
// registered for the test app, in the gradle.properties of your Gradle home.
val testKeystore = providers.gradleProperty("metaltv.testKeystore").orNull

// The key of public releases. Only the release workflow sets this: see docs/release-android.md.
val releaseKeystore = providers.environmentVariable("ANDROID_KEYSTORE").orNull

// The only place to change the version. Android and Google Play compare the number made from it.
val appVersion = "0.5.1"
val versionNumber = appVersion.split(".").map(String::toInt).let { (major, minor, patch) ->
    require(minor < 100 && patch < 100) { "The version $appVersion has a part over 99" }
    major * 10_000 + minor * 100 + patch
}

android {
    namespace = "io.github.famanias.metaltv"
    compileSdk = 36
    defaultConfig {
        applicationId = "io.github.famanias.metaltv"
        minSdk = 26
        targetSdk = 36
        versionCode = versionNumber
        versionName = appVersion
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    if (testKeystore != null) {
        signingConfigs.getByName("debug") {
            storeFile = file(testKeystore)
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
    }
    if (releaseKeystore != null) {
        signingConfigs.create("release") {
            val password = providers.environmentVariable("ANDROID_KEYSTORE_PASSWORD").get()
            storeFile = file(releaseKeystore)
            storePassword = password
            keyAlias = "metaltv"
            keyPassword = password
        }
    }
    buildTypes {
        // Without the key, a release comes out unsigned, and phones refuse it.
        release { signingConfig = signingConfigs.findByName("release") }
        debug { applicationIdSuffix = ".test" }
        // To try on a phone: as fast as a release, but signed and named as the test app.
        create("trial") {
            initWith(getByName("release"))
            applicationIdSuffix = ".test"
            versionNameSuffix = "-trial"
            signingConfig = signingConfigs.getByName("debug")
        }
    }
    buildFeatures.compose = true
    buildFeatures.buildConfig = true
    testOptions.unitTests.isIncludeAndroidResources = true
    testOptions.unitTests.all {
        it.systemProperty("maven.repo.local", File(gradle.gradleUserHomeDir, "robolectric").path)
        it.systemProperty(
            "robolectric.dependency.repo.url",
            "https://maven-central.storage-download.googleapis.com/maven2",
        )
        it.systemProperty("robolectric.dependency.repo.id", "google-maven-central")
        it.systemProperty("shots", layout.buildDirectory.dir("shots").get().asFile.path)
        it.maxHeapSize = "2g"
    }
}

dependencies {
    // The newest that go with compileSdk 36.
    val compose = platform("androidx.compose:compose-bom:2026.06.01")
    implementation(compose)
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.10.0")
    implementation("com.google.android.gms:play-services-auth:22.0.0")
    implementation("androidx.media3:media3-exoplayer:1.11.2")
    implementation("androidx.media3:media3-transformer:1.11.2")
    implementation("androidx.media3:media3-effect:1.11.2")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.13.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-play-services:1.11.0")

    testImplementation(compose)
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.robolectric:robolectric:4.18.1")
    testImplementation("androidx.compose.ui:ui-test-junit4")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.11.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
